#!/bin/sh
set -eu
cat .hardening/bundle.part00 .hardening/bundle.part01 .hardening/bundle.part02 \
    .hardening/bundle.part03 .hardening/bundle.part04 .hardening/bundle.part05 \
    .hardening/bundle.part06 .hardening/bundle.part07 .hardening/bundle.part08 \
    .hardening/bundle.part09 > /tmp/bundle.b64
base64 -d /tmp/bundle.b64 > /tmp/bundle.tar.xz
echo "14853e16995b0c9909bca6aed3952e7de23e1acfd45bb1342aefc110b0852734  /tmp/bundle.tar.xz" | sha256sum -c -
tar -xJf /tmp/bundle.tar.xz
echo applied
