// SPDX-License-Identifier: AGPL-3.0-or-later
//! Drawing on the GPU (#915, the cargo feature `gpu`): each window's picture, from shared memory or from the GPU's own
//! buffers (linux-dmabuf), is a texture, and a frame draws them into a buffer the display shows, turned as the panel is,
//! with nothing read back by the CPU. What a frame shows is what paint.rs paints on the CPU, pixel for pixel.

use crate::paint::{self, Rect, Turn};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::gles::{ffi, GlesError, GlesRenderer, GlesTexture};
use smithay::backend::renderer::{Bind, Color32F, Frame, ImportMem, Renderer, Texture};
use smithay::utils::{Physical, Rectangle, Size, Transform};

/// A window's picture, at `place`; drawn only where it is `seen`.
pub struct Layer<'a> {
    /// None: it has drawn nothing (black).
    pub texture: Option<&'a GlesTexture>,
    pub place: Rect,
    pub seen: Rect,
}

pub struct Gpu {
    pub renderer: GlesRenderer,
    pointer: GlesTexture,
    /// The panel's own size, w x h, and how the picture is turned onto it.
    size: (i32, i32),
    turn: Turn,
}

impl Gpu {
    pub fn new(mut renderer: GlesRenderer, w: i32, h: i32, turn: Turn) -> Result<Gpu, GlesError> {
        let pointer = renderer.import_memory(&pointer_pixels(), Fourcc::Argb8888, (11, 16).into(), false)?;
        Ok(Gpu { renderer, pointer, size: (w, h), turn })
    }

    /// Whether the OpenGL is one Mesa draws on the CPU (llvmpipe, softpipe), which a display with no GPU driver gets
    /// silently: slower than the dumb buffers, so it counts as no GPU (as for the UI on the display, #911).
    pub fn software(&mut self) -> bool {
        let name = self.renderer.with_context(|gl| {
            // SAFETY: the context is current; GetString returns a static string or null.
            let s = unsafe { gl.GetString(ffi::RENDERER) };
            if s.is_null() { String::new() } else { unsafe { std::ffi::CStr::from_ptr(s.cast()) }.to_string_lossy().into_owned() }
        });
        name.map_or(true, |n| ["llvmpipe", "softpipe", "swrast"].iter().any(|s| n.to_lowercase().contains(s)))
    }

    /// Draws a whole frame into `target`: black, then each layer where it is seen, then the pointer, tip at (x, y).
    /// Returns once the GPU has drawn it, so a client's buffer it read may be let go and the display may show it.
    // shortcut: every frame is drawn whole, and waited for; damage by buffer age if a board shows the GPU busy.
    pub fn draw<T>(&mut self, target: &mut T, layers: &[Layer], pointer: Option<(i32, i32)>) -> Result<(), GlesError>
    where
        GlesRenderer: Bind<T>,
    {
        let (w, h) = self.size;
        let (pw, ph) = self.turn.picture(w as usize, h as usize);
        let all = Rectangle::<i32, Physical>::from_size((pw, ph).into());
        let mut fb = self.renderer.bind(target)?;
        let mut frame = self.renderer.render(&mut fb, Size::from((w, h)), transform(self.turn))?;
        frame.clear(Color32F::BLACK, &[all])?;
        for l in layers {
            let (Some(texture), Some(seen)) = (l.texture, l.place.meet(l.seen)) else { continue };
            let size = texture.size();
            // As on the CPU: the buffer's top left at the place's, cut to the place; its alpha not used.
            let Some(drawn) = Rect::new(l.place.x, l.place.y, size.w, size.h).meet(seen) else { continue };
            let src = Rectangle::new((drawn.x - l.place.x, drawn.y - l.place.y).into(), (drawn.w, drawn.h).into()).to_f64();
            let dst = Rectangle::new((drawn.x, drawn.y).into(), (drawn.w, drawn.h).into());
            let whole = [Rectangle::from_size(dst.size)];
            Frame::render_texture_from_to(&mut frame, texture, src, dst, &whole, &whole, Transform::Normal, 1.0)?;
        }
        if let Some((x, y)) = pointer {
            let r = paint::pointer_rect(x, y);
            let dst = Rectangle::new((r.x, r.y).into(), (r.w, r.h).into());
            Frame::render_texture_from_to(&mut frame, &self.pointer, Rectangle::from_size((r.w, r.h).into()).to_f64(), dst, &[Rectangle::from_size(dst.size)], &[], Transform::Normal, 1.0)?;
        }
        let sync = frame.finish()?;
        let _ = sync.wait();
        Ok(())
    }
}

/// The panel turned as paint.rs turns it (Slint's KMS backend's SLINT_KMS_ROTATION), in Smithay's terms.
fn transform(turn: Turn) -> Transform {
    match turn {
        Turn::No => Transform::Normal,
        Turn::Quarter => Transform::_90,
        Turn::Half => Transform::_180,
        Turn::ThreeQuarters => Transform::_270,
    }
}

/// The pointer's picture as ARGB in memory (blue, green, red, alpha), clear where paint.rs paints nothing.
fn pointer_pixels() -> Vec<u8> {
    let mut pixels = vec![0u8; 11 * 16 * 4];
    for (y, row) in paint::POINTER.iter().enumerate() {
        for (x, c) in row.iter().enumerate().filter(|(_, c)| **c != b' ') {
            let v = if *c == b'#' { 0 } else { 0xff };
            pixels[(y * 11 + x) * 4..][..4].copy_from_slice(&[v, v, v, 0xff]);
        }
    }
    pixels
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::paint::Panel;
    use smithay::backend::egl::{EGLContext, EGLDevice, EGLDisplay};
    use smithay::backend::renderer::gles::GlesRenderbuffer;
    use smithay::backend::renderer::{ExportMem, Offscreen};

    /// Mesa's software device, which stands in for a GPU here.
    pub fn software(w: i32, h: i32, turn: Turn) -> Gpu {
        let device = EGLDevice::enumerate().expect("EGL devices").find(EGLDevice::is_software).expect("Mesa's software device (llvmpipe)");
        // SAFETY: the device lives as long as the program.
        let display = unsafe { EGLDisplay::new(device) }.unwrap();
        // SAFETY: a context of this test's alone.
        let renderer = unsafe { GlesRenderer::new(EGLContext::new(&display).unwrap()) }.unwrap();
        Gpu::new(renderer, w, h, turn).unwrap()
    }

    impl Gpu {
        /// The panel's pixels drawn into `target`, as 0x00rrggbb.
        pub fn read(&mut self, target: &mut GlesRenderbuffer, w: i32, h: i32) -> Vec<u32> {
            let fb = self.renderer.bind(target).unwrap();
            let mapping = self.renderer.copy_framebuffer(&fb, Rectangle::from_size((w, h).into()), Fourcc::Abgr8888).unwrap();
            drop(fb);
            // In the order of the buffer's memory, which is the order the display scans it.
            let bytes = self.renderer.map_texture(&mapping).unwrap();
            bytes.chunks(4).map(|p| u32::from_be_bytes([0, p[0], p[1], p[2]])).collect()
        }
    }

    /// A picture of a few colors, so a pixel in the wrong place shows.
    fn picture(renderer: &mut GlesRenderer, w: i32, h: i32, seed: u32) -> (GlesTexture, Vec<u32>) {
        let pixels: Vec<u32> = (0..w * h).map(|i| (i as u32).wrapping_mul(0x9e37_79b9).wrapping_add(seed) & 0x00ff_ffff).collect();
        let bytes: Vec<u8> = pixels.iter().flat_map(|p| (p | 0xff00_0000).to_le_bytes()).collect();
        (renderer.import_memory(&bytes, Fourcc::Argb8888, (w, h).into(), false).unwrap(), pixels)
    }

    #[test]
    fn the_gpu_draws_what_the_cpu_paints() {
        // The UI above a bar of 4, an app smaller than its place below it (black round it), and the pointer.
        for turn in [Turn::No, Turn::Quarter, Turn::Half, Turn::ThreeQuarters] {
            let (w, h) = match turn {
                Turn::No | Turn::Half => (30, 20),
                _ => (20, 30),
            };
            let mut gpu = software(w, h, turn);
            let (pw, ph) = turn.picture(w as usize, h as usize);
            let (ui, ui_pixels) = picture(&mut gpu.renderer, pw, ph, 7);
            let (app, app_pixels) = picture(&mut gpu.renderer, pw - 3, ph - 6, 99);
            let (all, below) = (Rect::new(0, 0, pw, ph), Rect::new(0, 4, pw, ph - 4));
            let layers = [Layer { texture: Some(&ui), place: all, seen: Rect { h: 4, ..all } }, Layer { texture: Some(&app), place: below, seen: below }];
            let mut target = gpu.renderer.create_buffer(Fourcc::Abgr8888, (w, h).into()).unwrap();
            gpu.draw(&mut target, &layers, Some((pw - 6, 2))).unwrap();
            let drawn = gpu.read(&mut target, w, h);

            let mut memory = vec![0u32; (w * h) as usize];
            let mut panel = Panel { pixels: memory.as_mut_ptr(), pitch: w as usize, w: w as usize, h: h as usize, turn };
            panel.paint(Rect { h: 4, ..all }, |x, y| ui_pixels[y * pw as usize + x]);
            panel.paint(Rect::new(0, 4, pw - 3, ph - 6), |x, y| app_pixels[(y - 4) * (pw - 3) as usize + x]);
            paint::paint_pointer(&mut panel, pw - 6, 2);
            assert_eq!(drawn, memory, "{turn:?}");
        }
    }

    #[test]
    fn mesas_software_opengl_counts_as_no_gpu() {
        assert!(software(4, 4, Turn::No).software());
    }
}
