# Bundles of the gain example for the checks of Layouts per plugin id (#699), by KIND:
#   own      its layout in its id's own folder, Layouts/<id>/, beside a plain Layouts/ file the check must not read for
#            it (it is not a layout), both widgets/ folders (RFC 0051's), and a folder for an id the bundle lacks
#   hostile  that, and a folder whose name cannot be a plugin id
#   case     its layout in a folder that is its id but for case, and a Widgets/ folder
#   link     its id's folder a link to a folder outside the bundle
#   widget   its layout, version 2, with a widget that runs a timer (RFC 0051: the widget check refuses it)
#   memory   the same, the widget 32 images of 2048 by 2048 pixels (blank.png, 590 bytes; 12 MiB or more each when decoded):
#            the check's child is stopped at its memory limit
# cmake -DBUILD=<gain .clap> -DLAYOUT=<gain.json> -DOUT=<folder> -DKIND=<kind> -P layout_bundle.cmake
file(REMOVE_RECURSE "${OUT}")
file(COPY "${BUILD}" DESTINATION "${OUT}")
file(MAKE_DIRECTORY "${OUT}/Layouts")
file(WRITE "${OUT}/Layouts/other.json" "{")
if(KIND STREQUAL "own" OR KIND STREQUAL "hostile")
    file(MAKE_DIRECTORY "${OUT}/Layouts/widgets" "${OUT}/Layouts/org.oscairn.example.gain/widgets" "${OUT}/Layouts/org.not.here")
    file(COPY "${LAYOUT}" DESTINATION "${OUT}/Layouts/org.oscairn.example.gain")
    file(WRITE "${OUT}/Layouts/org.not.here/broken.json" "{")
endif()
if(KIND STREQUAL "hostile")
    file(MAKE_DIRECTORY "${OUT}/Layouts/org example")  # a space: no plugin id, and a name every platform can hold
elseif(KIND STREQUAL "case")
    file(MAKE_DIRECTORY "${OUT}/Layouts/ORG.OSCAIRN.EXAMPLE.GAIN" "${OUT}/Layouts/Widgets")
    file(COPY "${LAYOUT}" DESTINATION "${OUT}/Layouts/ORG.OSCAIRN.EXAMPLE.GAIN")
elseif(KIND STREQUAL "widget")
    file(WRITE "${OUT}/Layouts/other.json" "{\"format\":\"oscairn.layout\",\"version\":2,\"screen\":{\"mode\":\"compact\",\"min\":{\"width\":320,\"height\":240}},\"pages\":[{\"id\":\"main\",\"elements\":[{\"element\":\"widget\",\"source\":\"widgets/ticks.slint\",\"component\":\"Ticks\",\"api\":1,\"parameters\":[{\"module\":\"Output\",\"field\":\"\",\"index\":0}],\"fallback\":{\"element\":\"knob\",\"parameter\":{\"module\":\"Output\",\"field\":\"\",\"index\":0}},\"place\":{\"x\":0,\"y\":0,\"w\":12,\"h\":4}}]}]}")
    file(RENAME "${OUT}/Layouts/other.json" "${OUT}/Layouts/gain.json")
    file(WRITE "${OUT}/Layouts/widgets/ticks.slint" "import { OscairnWidget } from \"@oscairn/widget-1.slint\";\nexport component Ticks inherits OscairnWidget {\n    in property <[float]> values;\n    callback set(int, float);\n    Timer { interval: 1s; triggered => { root.set(0, 0.5); } }\n}\n")
elseif(KIND STREQUAL "memory")
    file(WRITE "${OUT}/Layouts/gain.json" "{\"format\":\"oscairn.layout\",\"version\":2,\"screen\":{\"mode\":\"compact\",\"min\":{\"width\":320,\"height\":240}},\"pages\":[{\"id\":\"main\",\"elements\":[{\"element\":\"widget\",\"source\":\"widgets/big.slint\",\"component\":\"Big\",\"api\":1,\"parameters\":[{\"module\":\"Output\",\"field\":\"\",\"index\":0}],\"fallback\":{\"element\":\"knob\",\"parameter\":{\"module\":\"Output\",\"field\":\"\",\"index\":0}},\"place\":{\"x\":0,\"y\":0,\"w\":12,\"h\":4}}]}]}")
    file(REMOVE "${OUT}/Layouts/other.json")
    set(images "")
    file(MAKE_DIRECTORY "${OUT}/Layouts/widgets")
    foreach(i RANGE 1 32)
        file(COPY_FILE "${CMAKE_CURRENT_LIST_DIR}/blank.png" "${OUT}/Layouts/widgets/i${i}.png")
        string(APPEND images "    Image { source: @image-url(\"i${i}.png\"); }\n")
    endforeach()
    file(WRITE "${OUT}/Layouts/widgets/big.slint" "import { OscairnWidget } from \"@oscairn/widget-1.slint\";\nexport component Big inherits OscairnWidget {\n    in property <[float]> values;\n${images}}\n")
elseif(KIND STREQUAL "link")
    file(MAKE_DIRECTORY "${OUT}-outside")
    file(COPY "${LAYOUT}" DESTINATION "${OUT}-outside")
    file(CREATE_LINK "${OUT}-outside" "${OUT}/Layouts/org.oscairn.example.gain" SYMBOLIC)
endif()
