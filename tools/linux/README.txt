Oscairn for Linux
=================

This folder runs from wherever it is unpacked: the program, its engine, plugin worker, scan
helper, bundled plugins, and themes are found beside bin/oscairn-ui.
Nothing is installed and no root is needed.

    bin/oscairn-ui

Or install it for your user, also without root, into ~/.local/opt/oscairn, with the desktop's menu
entry and the DAW plugins (CLAP in ~/.clap, VST3 in ~/.vst3):

    ./install.sh                    the app and every plugin format
    ./install.sh --formats vst3     the app and only these formats; one left out is removed
    ./install.sh --remove           removes them, and keeps your data

~/.local/opt/oscairn/install.sh does the same later, when this folder is gone.

Start it from there, or link it onto your PATH:

    ln -s "$PWD/bin/oscairn-ui" ~/.local/bin/oscairn-ui

It needs a desktop with X11 (or XWayland) and these packages, on Ubuntu 24.04 or Debian 13 or
later (x86_64 or arm64):

    sudo apt-get install libasound2t64 libcurl4t64 libfreetype6 libfontconfig1 libx11-6 \
        libxext6 libxinerama1 libxrandr2 libxcursor1 libxi6

Older systems have an older C++ runtime than the build needs.

share/applications/oscairn.desktop and share/icons/ are for a desktop that lists Oscairn in
its menu: copy them under ~/.local/share/, with oscairn-ui on your PATH.

daw-plugins/ holds Oscairn as a DAW plugin (CLAP and VST3); its README.txt says where to copy it.

To try it without sound or a MIDI device: bin/oscairn-ui --audio null

This release comes with the instruments Oscairn FM, VA, Organ, the Sampler, Effects and the
Arpeggiator (bin/Preinstalled), which Oscairn installs when it first starts.

Licenses, and where the source of this exact build is: Licenses/.
https://github.com/oscairn/oscairn
