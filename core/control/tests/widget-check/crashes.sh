#!/bin/sh
# A widget check that crashes (core/control/CMakeLists.txt): the plugin check must refuse what it could not check.
echo "ok: a line before the crash"
kill -SEGV $$
