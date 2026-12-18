#!/bin/sh
set -eu
mkdir -p /runtime/app /runtime/data /runtime/tmp
chown 10001:10001 /runtime/data
chmod 1777 /runtime/tmp
install -m 755 target/release/case-monitor /runtime/app/case-monitor
ldd target/release/case-monitor | awk '/=> \// {print $3} /^[[:space:]]*\// {print $1}' | while read -r lib; do
  cp -L --parents "$lib" /runtime
done
cp --parents /etc/ssl/certs/ca-certificates.crt /usr/share/zoneinfo/Asia/Shanghai /runtime
