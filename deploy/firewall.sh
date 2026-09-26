#!/usr/bin/env bash
# Let only Cloudflare reach port 443, so nobody can skip Cloudflare and hit the VM
# directly (and so the app can trust the CF-Connecting-IP header).
#
# Docker-published ports bypass the host's INPUT chain, so the rule goes in Docker's
# DOCKER-USER chain. Run as root after Docker has started, and again on each boot:
#
#   sudo crontab -e
#   @reboot sleep 60 && /home/ubuntu/modular-dash/deploy/firewall.sh
#   0 4 * * 1 /home/ubuntu/modular-dash/deploy/firewall.sh     # pick up new Cloudflare ranges
set -euo pipefail

CHAIN=CLOUDFLARE-ONLY

apply() {
    local ipt="$1" list="$2"
    local ranges
    ranges="$(curl -fsS "https://www.cloudflare.com/$list")"
    [ -n "$ranges" ] || { echo "empty Cloudflare range list: $list" >&2; exit 1; }

    "$ipt" -N "$CHAIN" 2>/dev/null || "$ipt" -F "$CHAIN"
    for range in $ranges; do
        "$ipt" -A "$CHAIN" -s "$range" -j RETURN
    done
    "$ipt" -A "$CHAIN" -j DROP

    # Remove earlier versions of the hook. Without an interface match they also caught
    # Caddy's replies and the app's own outgoing HTTPS calls (news feeds, MIH, APIs).
    while "$ipt" -D DOCKER-USER -p tcp -m conntrack --ctorigdstport 443 -j "$CHAIN" 2>/dev/null; do :; done
    while "$ipt" -D DOCKER-USER -p tcp -m conntrack --ctorigdstport 443 --ctdir ORIGINAL -j "$CHAIN" 2>/dev/null; do :; done

    # Only new traffic arriving from the internet on the external interface, addressed to
    # port 443 before Docker's DNAT rewrote it. Containers' outbound traffic comes in on
    # Docker's bridge, and replies travel in the other direction, so neither is touched.
    local hook=(-i "$EXT_IF" -p tcp -m conntrack --ctorigdstport 443 --ctdir ORIGINAL -j "$CHAIN")
    if ! "$ipt" -C DOCKER-USER "${hook[@]}" 2>/dev/null; then
        "$ipt" -I DOCKER-USER "${hook[@]}"
    fi
    echo "$ipt: port 443 limited to $(echo "$ranges" | wc -w | tr -d ' ') Cloudflare ranges"
}

EXT_IF="${EXT_IF:-$(ip -4 route show default | awk '{print $5; exit}')}"
[ -n "$EXT_IF" ] || { echo "could not find the external interface; set EXT_IF" >&2; exit 1; }
echo "external interface: $EXT_IF"

if ! iptables -L DOCKER-USER -n >/dev/null 2>&1; then
    echo "DOCKER-USER chain not found; start Docker first" >&2
    exit 1
fi

apply iptables ips-v4
if ip6tables -L DOCKER-USER -n >/dev/null 2>&1; then
    apply ip6tables ips-v6
fi
