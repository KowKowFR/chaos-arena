#!/bin/sh
# Writes /tmp/referee.conf, which the server of default.conf includes: where
# /api/ goes, and the DNS servers nginx asks for that address.
#
# The entry point of the nginx image runs the scripts of /docker-entrypoint.d/
# before it starts nginx. When this one fails, the container stops: a
# REFEREE_URL that nginx could not use is reported here, at start.
#
# REFEREE_URL is http://<host>:<port>, without a path: requests keep the path
# the browser sent. The image defaults to the referee's Service in the
# cluster. nginx looks the host up when a request needs it, not when it
# starts, so the UI starts and passes its probes while the referee is not
# deployed yet, and follows a new address of the referee within 10 s.
set -eu

ME=$(basename "$0")

url=${REFEREE_URL:-}
address=${url#http://}
address=${address%/}
case $url in
http://*) ;;
*) address='' ;;
esac
case $address in
'' | */* | *[!A-Za-z0-9.:_-]*)
    echo "$ME: REFEREE_URL must be http://<host>:<port> without a path, got '$url'" >&2
    exit 1
    ;;
esac

# Every DNS server of the container, IPv6 ones in brackets. nginx does not
# read /etc/resolv.conf, and asks for the name as written (no search domain):
# the host of REFEREE_URL is a full name.
resolvers=$(awk '$1 == "nameserver" { printf "%s%s", sep, ($2 ~ /:/ ? "[" $2 "]" : $2); sep = " " }' /etc/resolv.conf)
if [ -z "$resolvers" ]; then
    echo "$ME: /etc/resolv.conf names no DNS server, so nginx could not look the referee up" >&2
    exit 1
fi

# `ipv6=off`: the pods of the cluster have IPv4 addresses only.
cat > /tmp/referee.conf <<EOF
# Written by $ME when the container started.
resolver $resolvers valid=10s ipv6=off;
resolver_timeout 5s;
set \$referee http://$address;
EOF

echo "$ME: /api/ goes to http://$address, looked up through $resolvers"
