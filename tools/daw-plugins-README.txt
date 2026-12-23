Oscairn as a DAW plugin
=======================

One instance plays one Performance. Copy the formats your DAW loads into their folders, make a
folder that is not there, then have the DAW scan for plugins:

macOS
    Oscairn.clap         ~/Library/Audio/Plug-Ins/CLAP/
    Oscairn.vst3         ~/Library/Audio/Plug-Ins/VST3/
    Oscairn.component    ~/Library/Audio/Plug-Ins/Components/    (Audio Unit)

Linux
    Oscairn.clap         ~/.clap/
    Oscairn.vst3         ~/.vst3/

To remove a format, delete it from its folder.

The plugin has no window yet, so a Performance cannot be picked in the DAW: until then it is for
trying whether a DAW loads it.

VST is a trademark of Steinberg Media Technologies GmbH, Audio Units of Apple Inc.
