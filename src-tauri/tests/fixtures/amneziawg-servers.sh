#!/bin/sh
# Runs in the amneziawg-go image. Starts three servers that share one client
# key and prints a client config for each: plain WireGuard, AmneziaWG 2 and
# AmneziaWG 3. Each config's Endpoint is HOST:<container port>; the test
# fills in where it reaches that port. Every tunnel reaches an HTTP server
# at <subnet>.1:8080.
set -eu

client_key=$(awg genkey)
client_pub=$(printf %s "$client_key" | awg pubkey)
header_key=$(awg genkey)
mkdir -p /tmp/awg

serve() {
  name=$1
  port=$2
  subnet=$3
  settings=$4
  key=$(awg genkey)
  pub=$(printf %s "$key" | awg pubkey)
  printf '[Interface]\nPrivateKey = %s\nListenPort = %s\n%s\n[Peer]\nPublicKey = %s\nAllowedIPs = %s.2/32\n' \
    "$key" "$port" "$settings" "$client_pub" "$subnet" >"/tmp/awg/$name.conf"
  amneziawg-go "$name" >/dev/null 2>&1
  awg setconf "$name" "/tmp/awg/$name.conf"
  ip address add "$subnet.1/24" dev "$name"
  ip link set "$name" up
  printf '=== %s\n[Interface]\nPrivateKey = %s\nAddress = %s.2/32\n%s\n[Peer]\nPublicKey = %s\nEndpoint = HOST:%s\nAllowedIPs = %s.0/24\n' \
    "$name" "$client_key" "$subnet" "$settings" "$pub" "$port" "$subnet"
}

serve wg0 51820 10.65.0 ""
serve awg2 51821 10.66.0 "Jc = 4
Jmin = 40
Jmax = 70
S1 = 52
S2 = 73
S3 = 21
S4 = 9
H1 = 1102345566-1102345600
H2 = 1931114211-1931114300
H3 = 300000-300099
H4 = 771122000-771122999
I1 = <b 0xc000000001><r 12><t>"
serve awg3 51822 10.67.0 "Jc = 2
Jmin = 20
Jmax = 30
S1 = 33
S2 = 41
S3 = 17
S4 = 24
H1 = 600-699
H2 = 700-799
H3 = 800-899
H4 = 900-999
HeaderProtectionKey = $header_key
RandomTrailers = on
ContentPaddingAddition = 16-64"

(while true; do
  printf 'HTTP/1.1 200 OK\r\nContent-Length: 13\r\nConnection: close\r\n\r\nWG-TUNNEL-OK\n' | nc -l -p 8080 >/dev/null 2>&1
done) >/dev/null 2>&1 &
