// SPDX-License-Identifier: AGPL-3.0-or-later
//! The display: two frame buffers, one shown while the other is painted. The kernel's (DRM "dumb" buffers and page
//! flips, no GPU library), the GPU's (GBM buffers drawn with OpenGL ES, the cargo feature `gpu`), or memory for the tests.

use crate::paint::{Panel, Rect, Turn};
use drm::buffer::{Buffer, DrmFourcc};
#[cfg(all(test, feature = "gpu"))]
use smithay::backend::allocator::Fourcc;
use drm::control::{connector, crtc, framebuffer, Device as _, Event, Mode, ModeTypeFlags, PageFlipFlags};
use drm::Device as _;
use std::io::{Error, Result};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, RawFd};

struct Card(std::fs::File);
impl AsFd for Card {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}
impl drm::Device for Card {}
impl drm::control::Device for Card {}

struct Output {
    card: Card,
    connector: connector::Handle,
    crtc: crtc::Handle,
    mode: Mode,
    buffers: [framebuffer::Handle; 2],
    /// The mode is set with the first frame, so the splash stays until there is a picture.
    set: bool,
}

/// What the two frame buffers are.
enum Buffers {
    /// Dumb buffers the CPU paints.
    Dumb([Panel; 2]),
    #[cfg(feature = "gpu")]
    Gpu(Box<crate::gpu::Gpu>, [Target; 2]),
}

/// A buffer the GPU draws into: one the display shows, or memory for the tests.
#[cfg(feature = "gpu")]
pub enum Target {
    /// The buffer object is kept as long as its framebuffer.
    Scanout(smithay::backend::allocator::dmabuf::Dmabuf, #[allow(dead_code)] smithay::backend::allocator::gbm::GbmBuffer),
    #[cfg(test)]
    Memory(smithay::backend::renderer::gles::GlesRenderbuffer),
}

pub struct Screen {
    buffers: Buffers,
    /// The panel's own size, and how the picture is turned onto it.
    size: (usize, usize),
    turn: Turn,
    back: usize,
    /// A flip is on its way: neither buffer may be painted.
    pub flipping: bool,
    /// None: memory only (the tests).
    output: Option<Output>,
}

impl Screen {
    /// The first card with a display connected; `gpu`: drawn with OpenGL ES where the card has a GPU driver, else with
    /// dumb buffers on the CPU.
    pub fn open(turn: Turn, gpu: bool) -> Result<Screen> {
        let mut why = Error::other("no display");
        for n in 0..8 {
            let path = format!("/dev/dri/card{n}");
            if !std::path::Path::new(&path).exists() {
                continue;
            }
            match Screen::open_card(&path, turn, gpu) {
                Ok(screen) => return Ok(screen),
                Err(e) => why = Error::other(format!("{path}: {e}")),
            }
        }
        Err(why)
    }

    fn open_card(path: &str, turn: Turn, gpu: bool) -> Result<Screen> {
        let card = Card(std::fs::OpenOptions::new().read(true).write(true).open(path)?);
        // Ours alone (the first to open it is made the master; asked for, another's hold on it is an error here).
        card.acquire_master_lock()?;
        let resources = card.resource_handles()?;
        let connector = resources
            .connectors()
            .iter()
            .filter_map(|&c| card.get_connector(c, false).ok())
            .find(|c| c.state() == connector::State::Connected)
            .ok_or_else(|| Error::other("nothing connected"))?;
        // The mode Slint's KMS backend takes: the preferred one, else the largest.
        let size = |m: &Mode| u32::from(m.size().0) * u32::from(m.size().1);
        let mode = *connector.modes().iter().max_by_key(|m| (m.mode_type().contains(ModeTypeFlags::PREFERRED), size(m))).ok_or_else(|| Error::other("no mode"))?;
        let current = connector.current_encoder().and_then(|e| card.get_encoder(e).ok()).and_then(|e| e.crtc());
        let possible = || connector.encoders().iter().filter_map(|&e| card.get_encoder(e).ok()).flat_map(|e| resources.filter_crtcs(e.possible_crtcs())).next();
        let crtc = current.or_else(possible).ok_or_else(|| Error::other("no crtc"))?;
        let (w, h) = (mode.size().0, mode.size().1);
        let _ = gpu;
        #[cfg(feature = "gpu")]
        if gpu {
            match open_gpu(&card, w.into(), h.into(), turn) {
                Ok((drawn, targets, buffers)) => {
                    eprintln!("oscairn-compositor: {path}, {w} x {h}, {turn:?}, on the GPU");
                    let output = Output { connector: connector.handle(), crtc, mode, buffers, set: false, card };
                    let buffers = Buffers::Gpu(Box::new(drawn), targets);
                    return Ok(Screen { buffers, size: (w.into(), h.into()), turn, back: 0, flipping: false, output: Some(output) });
                }
                Err(e) => eprintln!("oscairn-compositor: no GPU ({e}): drawn on the CPU"),
            }
        }
        let make = || -> Result<(framebuffer::Handle, Panel)> {
            let mut buffer = card.create_dumb_buffer((w.into(), h.into()), DrmFourcc::Xrgb8888, 32)?;
            let handle = card.add_framebuffer(&buffer, 24, 32)?;
            let pitch = buffer.pitch() as usize / 4;
            let mut map = card.map_dumb_buffer(&mut buffer)?;
            map.fill(0);
            let pixels = map.as_mut_ptr().cast::<u32>();
            std::mem::forget(map); // mapped as long as the program runs, as its buffer lives as long as the card is open
            Ok((handle, Panel { pixels, pitch, w: w.into(), h: h.into(), turn }))
        };
        let ((first, a), (second, b)) = (make()?, make()?);
        eprintln!("oscairn-compositor: {path}, {w} x {h}, {turn:?}");
        let output = Output { connector: connector.handle(), crtc, mode, buffers: [first, second], set: false, card };
        Ok(Screen { buffers: Buffers::Dumb([a, b]), size: (w.into(), h.into()), turn, back: 0, flipping: false, output: Some(output) })
    }

    pub fn picture(&self) -> Rect {
        let (w, h) = self.turn.picture(self.size.0, self.size.1);
        Rect::new(0, 0, w, h)
    }

    /// The buffer to paint, when the CPU paints them.
    pub fn back(&mut self) -> Option<&mut Panel> {
        match &mut self.buffers {
            Buffers::Dumb(panels) => Some(&mut panels[self.back]),
            #[cfg(feature = "gpu")]
            Buffers::Gpu(..) => None,
        }
    }

    /// The GPU and the buffer to draw, when the GPU draws them.
    #[cfg(feature = "gpu")]
    pub fn gpu(&mut self) -> Option<(&mut crate::gpu::Gpu, &mut Target)> {
        match &mut self.buffers {
            Buffers::Dumb(_) => None,
            Buffers::Gpu(gpu, targets) => Some((gpu, &mut targets[self.back])),
        }
    }

    /// The device the GPU's buffers are on (for linux-dmabuf's feedback), when it draws.
    #[cfg(feature = "gpu")]
    pub fn device(&self) -> Option<libc::dev_t> {
        use std::os::unix::fs::MetadataExt;
        let o = self.output.as_ref()?;
        matches!(self.buffers, Buffers::Gpu(..)).then(|| o.card.0.metadata().ok().map(|m| m.rdev() as libc::dev_t)).flatten()
    }

    pub fn events_fd(&self) -> Option<RawFd> {
        self.output.as_ref().map(|o| o.card.0.as_raw_fd())
    }

    /// Shows the back buffer; `flip_done` says when it is shown.
    pub fn flip(&mut self) -> Result<()> {
        if let Some(o) = &mut self.output {
            let buffer = o.buffers[self.back];
            if o.set {
                o.card.page_flip(o.crtc, buffer, PageFlipFlags::EVENT, None)?;
            } else {
                o.card.set_crtc(o.crtc, Some(buffer), (0, 0), &[o.connector], Some(o.mode))?;
                // The first flip, to the buffer just set, is for its event.
                o.card.page_flip(o.crtc, buffer, PageFlipFlags::EVENT, None)?;
                o.set = true;
            }
        }
        self.flipping = true;
        Ok(())
    }

    /// Whether the flip on its way is done; `ready`: the card has events to read.
    pub fn flip_done(&mut self, ready: bool) -> Result<bool> {
        match &self.output {
            None => Ok(self.flipping),
            Some(o) if ready => Ok(o.card.receive_events()?.any(|e| matches!(e, Event::PageFlip(_)))),
            Some(_) => Ok(false),
        }
    }

    pub fn flipped(&mut self) {
        self.flipping = false;
        self.back = 1 - self.back;
    }

    /// A display that is only memory.
    #[cfg(test)]
    pub fn memory(w: usize, h: usize, turn: Turn) -> Screen {
        let panel = || Panel { pixels: Box::leak(vec![0u32; w * h].into_boxed_slice()).as_mut_ptr(), pitch: w, w, h, turn };
        Screen { buffers: Buffers::Dumb([panel(), panel()]), size: (w, h), turn, back: 0, flipping: false, output: None }
    }

    /// A display that is memory the GPU draws into: Mesa's software device stands in for a GPU.
    #[cfg(all(test, feature = "gpu"))]
    pub fn gpu_memory(w: usize, h: usize, turn: Turn) -> Screen {
        use smithay::backend::renderer::Offscreen;
        let mut drawn = crate::gpu::tests::software(w as i32, h as i32, turn);
        let mut target = || Target::Memory(drawn.renderer.create_buffer(Fourcc::Abgr8888, (w as i32, h as i32).into()).unwrap());
        let targets = [target(), target()];
        Screen { buffers: Buffers::Gpu(Box::new(drawn), targets), size: (w, h), turn, back: 0, flipping: false, output: None }
    }

    /// The panel's pixels as shown now.
    #[cfg(test)]
    pub fn front(&mut self) -> Vec<u32> {
        let front = 1 - self.back;
        match &mut self.buffers {
            Buffers::Dumb(panels) => {
                let p = &panels[front];
                // SAFETY: a memory screen's panels are `pitch * h` pixels that live as long as the program.
                unsafe { std::slice::from_raw_parts(p.pixels, p.pitch * p.h) }.to_vec()
            }
            #[cfg(feature = "gpu")]
            Buffers::Gpu(gpu, targets) => match &mut targets[front] {
                Target::Memory(m) => gpu.read(m, self.size.0 as i32, self.size.1 as i32),
                Target::Scanout(..) => unreachable!("a memory screen's"),
            },
        }
    }
}

/// The GPU on the card, and two buffers it draws that the display can show; an error: no GPU driver, or one that draws on
/// the CPU.
#[cfg(feature = "gpu")]
fn open_gpu(card: &Card, w: i32, h: i32, turn: Turn) -> std::result::Result<(crate::gpu::Gpu, [Target; 2], [framebuffer::Handle; 2]), String> {
    use drm::control::FbCmd2Flags;
    use smithay::backend::allocator::dmabuf::AsDmabuf;
    use smithay::backend::allocator::gbm::{GbmBuffer, GbmBufferFlags, GbmDevice};
    use smithay::backend::egl::{EGLContext, EGLDisplay};
    use smithay::backend::renderer::gles::GlesRenderer;
    let e = |e: &dyn std::fmt::Display| e.to_string();
    let gbm = || GbmDevice::new(card.0.try_clone().map_err(|x| e(&x))?).map_err(|x| e(&x));
    // SAFETY: the EGL display holds its device, on a descriptor of its own.
    let egl = unsafe { EGLDisplay::new(gbm()?) }.map_err(|x| e(&x))?;
    let context = EGLContext::new(&egl).map_err(|x| e(&x))?;
    // SAFETY: the context is this program's alone, made current on this thread only.
    let renderer = unsafe { GlesRenderer::new(context) }.map_err(|x| e(&x))?;
    let mut drawn = crate::gpu::Gpu::new(renderer, w, h, turn).map_err(|x| e(&x))?;
    if drawn.software() {
        return Err("its OpenGL draws on the CPU".into());
    }
    let gbm = gbm()?;
    let make = || -> std::result::Result<(Target, framebuffer::Handle), String> {
        let bo = gbm.create_buffer_object::<()>(w as u32, h as u32, DrmFourcc::Xrgb8888, GbmBufferFlags::SCANOUT | GbmBufferFlags::RENDERING).map_err(|x| e(&x))?;
        let handle = card.add_planar_framebuffer(&bo, FbCmd2Flags::empty()).map_err(|x| e(&x))?;
        let bo = GbmBuffer::from_bo(bo, true);
        let dmabuf = bo.export().map_err(|x| e(&x))?;
        Ok((Target::Scanout(dmabuf, bo), handle))
    };
    let ((a, first), (b, second)) = (make()?, make()?);
    Ok((drawn, [a, b], [first, second]))
}
