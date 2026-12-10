#!/usr/bin/env bash
# Installs the package from dist/ in a clean container and runs it.
set -euo pipefail

if command -v apt-get >/dev/null; then
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
    if [ "$GUI" = true ]; then
        apt-get install -y -qq ./dist/*.deb xvfb xauth libgl1-mesa-dri
    else
        apt-get install -y -qq --no-install-recommends ./dist/*.deb
    fi
elif [ "$GUI" = true ]; then
    dnf install -y -q ./dist/*.rpm xorg-x11-server-Xvfb xorg-x11-xauth
else
    dnf install -y -q --setopt=install_weak_deps=False ./dist/*.rpm
fi

netdrift --version | grep -F "$VERSION"

code=0
netdrift check --mock --no-color -i tests/fixtures/demo/inventory.toml > /tmp/out.txt || code=$?
cat /tmp/out.txt
test "$code" -eq 1
grep -q "3 of 5 device(s) need attention" /tmp/out.txt

if [ "$GUI" = true ]; then
    LIBGL_ALWAYS_SOFTWARE=1 timeout 120 xvfb-run -a -s "-screen 0 1400x900x24" \
        netdrift -i tests/fixtures/demo/inventory.toml --screenshot /tmp/shot.png
    test -s /tmp/shot.png
    echo "dashboard draws"
fi
