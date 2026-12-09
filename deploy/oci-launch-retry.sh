#!/usr/bin/env bash
# Retries launching the A1 instance in every availability domain until one has capacity.
# The AD that holds the cloned boot volume boots from it; the others boot a fresh Ubuntu image.
set -uo pipefail

CLONE_NAME="${CLONE_NAME:-nepal-glance-boot-ad2}"
SUBNET_NAME="${SUBNET_NAME:-public subnet-nepalglance-net}"
INSTANCE_NAME="${INSTANCE_NAME:-nepal-glance}"
OCPUS="${OCPUS:-2}"
MEMORY_GB="${MEMORY_GB:-12}"
INTERVAL="${INTERVAL:-120}"
MAX_ATTEMPTS="${MAX_ATTEMPTS:-0}"
SSH_KEY="${SSH_KEY:-$HOME/.ssh/id_rsa.pub}"
BOOT_GB="${BOOT_GB:-50}"

log() { echo "[$(date '+%H:%M:%S')] $*"; }

TENANCY=$(awk -F' *= *' '/^tenancy/{print $2; exit}' ~/.oci/config)
[ -n "$TENANCY" ] || { log "No tenancy in ~/.oci/config"; exit 1; }

read -r BOOT_VOLUME_ID AD < <(oci bv boot-volume list --compartment-id "$TENANCY" --all \
  --query "data[?\"display-name\"=='$CLONE_NAME' && \"lifecycle-state\"=='AVAILABLE'] | [0].[id, \"availability-domain\"]" \
  --output json | jq -r 'if . then join(" ") else empty end')
[ -n "${BOOT_VOLUME_ID:-}" ] || { log "Boot volume '$CLONE_NAME' not found or not AVAILABLE"; exit 1; }

SUBNET_ID=$(oci network subnet list --compartment-id "$TENANCY" --all \
  --query "data[?\"display-name\"=='$SUBNET_NAME'] | [0].id" --raw-output)
[ -n "$SUBNET_ID" ] && [ "$SUBNET_ID" != "null" ] || { log "Subnet '$SUBNET_NAME' not found"; exit 1; }

IMAGE_ID=$(oci compute image list --compartment-id "$TENANCY" --operating-system "Canonical Ubuntu" \
  --operating-system-version "24.04" --shape VM.Standard.A1.Flex --sort-by TIMECREATED --sort-order DESC \
  --query 'data[0].id' --raw-output)
[ -n "$IMAGE_ID" ] && [ "$IMAGE_ID" != "null" ] || { log "No Ubuntu 24.04 image for A1"; exit 1; }

ADS=$(oci iam availability-domain list --compartment-id "$TENANCY" --query 'data[].name' --output json | jq -r '.[]')

log "Boot volume: $BOOT_VOLUME_ID in $AD"
log "Ubuntu image: $IMAGE_ID for the other ADs"
log "Subnet: $SUBNET_ID"
log "Shape: VM.Standard.A1.Flex ${OCPUS} OCPU / ${MEMORY_GB} GB, trying $(echo $ADS) every ${INTERVAL}s"

launch() {
  local ad=$1 source
  if [ "$ad" = "$AD" ]; then
    source=(--source-boot-volume-id "$BOOT_VOLUME_ID")
  else
    source=(--image-id "$IMAGE_ID" --boot-volume-size-in-gbs "$BOOT_GB")
  fi
  oci --no-retry compute instance launch \
    --compartment-id "$TENANCY" \
    --availability-domain "$ad" \
    --display-name "$INSTANCE_NAME" \
    --shape VM.Standard.A1.Flex \
    --shape-config "{\"ocpus\": $OCPUS, \"memoryInGBs\": $MEMORY_GB}" \
    "${source[@]}" \
    --subnet-id "$SUBNET_ID" \
    --assign-public-ip true \
    --is-pv-encryption-in-transit-enabled true \
    --ssh-authorized-keys-file "$SSH_KEY" \
    --wait-for-state RUNNING --max-wait-seconds 600 2>&1
}

attempt=0
backoff=300
while true; do
  attempt=$((attempt + 1))
  for ad in $ADS; do
    out=$(launch "$ad")
    status=$?

    if [ $status -eq 0 ]; then
      instance_id=$(oci compute instance list --compartment-id "$TENANCY" --display-name "$INSTANCE_NAME" --lifecycle-state RUNNING --query 'data[0].id' --raw-output)
      ip=$(oci compute instance list-vnics --instance-id "$instance_id" --query 'data[0]."public-ip"' --raw-output)
      log "Launched in $ad on attempt $attempt: $instance_id"
      [ "$ad" = "$AD" ] || log "This is a fresh Ubuntu server: the data still has to be copied over"
      log "Public IP: $ip"
      osascript -e "display notification \"$ad, public IP $ip\" with title \"OCI instance is running\"" 2>/dev/null
      exit 0
    fi

    if echo "$out" | grep -qiE 'out of (host )?capacity'; then
      log "Attempt $attempt: $ad out of capacity"
      backoff=300
      sleep $((20 + RANDOM % 10))
    elif echo "$out" | grep -qiE 'too ?many ?requests|"status": 429'; then
      log "Attempt $attempt: rate limited in $ad, waiting ${backoff}s"
      sleep "$backoff"
      backoff=$((backoff * 2 > 1800 ? 1800 : backoff * 2))
    else
      log "Attempt $attempt failed in $ad with an unexpected error:"
      echo "$out"
      exit 1
    fi
  done
  if [ "$MAX_ATTEMPTS" -gt 0 ] && [ "$attempt" -ge "$MAX_ATTEMPTS" ]; then log "Stopping after $attempt attempts"; exit 2; fi
  sleep $((INTERVAL + RANDOM % 30))
done
