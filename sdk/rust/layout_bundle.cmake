# A bundle of the gain example whose layout is in its id's own folder, Layouts/<id>/ (#699), beside a plain Layouts/
# file the check must not read for it (it is not a layout), and both widgets/ folders; with HOSTILE, also a folder whose name cannot be a plugin id.
# cmake -DBUILD=<gain .clap> -DLAYOUT=<gain.json> -DOUT=<folder> [-DHOSTILE=ON] -P layout_bundle.cmake
file(REMOVE_RECURSE "${OUT}")
file(MAKE_DIRECTORY "${OUT}/Layouts/org.oscairn.example.gain")
file(COPY "${BUILD}" DESTINATION "${OUT}")
file(COPY "${LAYOUT}" DESTINATION "${OUT}/Layouts/org.oscairn.example.gain")
file(WRITE "${OUT}/Layouts/other.json" "{")
# The widget folders RFC 0051 reserves: the plain layouts' and the plugin's own (#699).
file(MAKE_DIRECTORY "${OUT}/Layouts/widgets" "${OUT}/Layouts/org.oscairn.example.gain/widgets")
if(HOSTILE)
    file(MAKE_DIRECTORY "${OUT}/Layouts/org example")  # a space: no plugin id, and a name every platform can hold
endif()
