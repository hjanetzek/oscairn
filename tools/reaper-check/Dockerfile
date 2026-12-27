# REAPER for Linux, headless under Xvfb, to play the DAW plugin in a real host (tools/reaper-check/run.sh).
# REAPER is evaluation software (reaper.fm): it is downloaded here, at a pinned version and hash, never shipped.
FROM ubuntu:24.04
RUN apt-get update && apt-get install -y --no-install-recommends xvfb xauth libgtk-3-0 libasound2t64 curl xz-utils ca-certificates python3 \
    && rm -rf /var/lib/apt/lists/*
ARG REAPER=reaper786
RUN set -eu; arch=$(uname -m); \
    case $arch in aarch64) sum=5b33b51db5dac1f74172b449eb765b9778df4dbdcb164d930a947d8cb3476656 ;; \
                  x86_64) sum=c2f9d8616bd1dc6175993b82451e1c6e352c6761e7ae6d72400a3f3dfb03bedb ;; esac; \
    curl -fsSL -o /tmp/r.tar.xz https://www.reaper.fm/files/7.x/${REAPER}_linux_$arch.tar.xz; \
    echo "$sum  /tmp/r.tar.xz" | sha256sum -c -; \
    mkdir /opt/reaper && tar xJf /tmp/r.tar.xz -C /opt/reaper --strip-components 2 && rm /tmp/r.tar.xz; \
    test -x /opt/reaper/reaper
