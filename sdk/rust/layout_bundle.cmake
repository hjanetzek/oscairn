# Bundles of the gain example for the checks of Layouts per plugin id (#699), by KIND:
#   own      its layout in its id's own folder, Layouts/<id>/, beside a plain Layouts/ file the check must not read for
#            it (it is not a layout), both widgets/ folders (RFC 0051's), and a folder for an id the bundle lacks
#   hostile  that, and a folder whose name cannot be a plugin id
#   case     its layout in a folder that is its id but for case, and a Widgets/ folder
#   link     its id's folder a link to a folder outside the bundle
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
elseif(KIND STREQUAL "link")
    file(MAKE_DIRECTORY "${OUT}-outside")
    file(COPY "${LAYOUT}" DESTINATION "${OUT}-outside")
    file(CREATE_LINK "${OUT}-outside" "${OUT}/Layouts/org.oscairn.example.gain" SYMBOLIC)
endif()
