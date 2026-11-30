#!/usr/bin/env bash
# Retries launching the A1 instance from the cloned boot volume until Oracle has capacity.
set -uo pipefail

CLONE_NAME="${CLONE_NAME:-nepal-glance-boot-ad2}"
SUBNET_NAME="${SUBNET_NAME:-public subnet-nepalglance-net}"
INSTANCE_NAME="${INSTANCE_NAME:-nepal-glance}"
OCPUS="${OCPUS:-2}"
MEMORY_GB="${MEMORY_GB:-12}"
INTERVAL="${INTERVAL:-120}"
MAX_ATTEMPTS="${MAX_ATTEMPTS:-0}"
SSH_KEY="${SSH_KEY:-$HOME/.ssh/id_rsa.pub}"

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

log "Boot volume: $BOOT_VOLUME_ID"
log "AD: $AD  Subnet: $SUBNET_ID"
log "Shape: VM.Standard.A1.Flex ${OCPUS} OCPU / ${MEMORY_GB} GB, retrying every ${INTERVAL}s"

attempt=0
backoff=300
while true; do
  attempt=$((attempt + 1))
  out=$(oci --no-retry compute instance launch \
    --compartment-id "$TENANCY" \
    --availability-domain "$AD" \
    --display-name "$INSTANCE_NAME" \
    --shape VM.Standard.A1.Flex \
    --shape-config "{\"ocpus\": $OCPUS, \"memoryInGBs\": $MEMORY_GB}" \
    --source-boot-volume-id "$BOOT_VOLUME_ID" \
    --subnet-id "$SUBNET_ID" \
    --assign-public-ip true \
    --is-pv-encryption-in-transit-enabled true \
    --ssh-authorized-keys-file "$SSH_KEY" \
    --wait-for-state RUNNING --max-wait-seconds 600 2>&1)
  status=$?

  if [ $status -eq 0 ]; then
    instance_id=$(oci compute instance list --compartment-id "$TENANCY" --display-name "$INSTANCE_NAME" --lifecycle-state RUNNING --query 'data[0].id' --raw-output)
    ip=$(oci compute instance list-vnics --instance-id "$instance_id" --query 'data[0]."public-ip"' --raw-output)
    log "Launched on attempt $attempt: $instance_id"
    log "Public IP: $ip"
    osascript -e "display notification \"Public IP $ip\" with title \"OCI instance is running\"" 2>/dev/null
    exit 0
  fi

  if echo "$out" | grep -qiE 'out of (host )?capacity'; then
    log "Attempt $attempt: out of capacity"
    if [ "$MAX_ATTEMPTS" -gt 0 ] && [ "$attempt" -ge "$MAX_ATTEMPTS" ]; then log "Stopping after $attempt attempts"; exit 2; fi
    backoff=300
    sleep $((INTERVAL + RANDOM % 30))
  elif echo "$out" | grep -qiE 'too ?many ?requests|"status": 429'; then
    log "Attempt $attempt: rate limited, waiting ${backoff}s"
    sleep "$backoff"
    backoff=$((backoff * 2 > 1800 ? 1800 : backoff * 2))
  else
    log "Attempt $attempt failed with an unexpected error:"
    echo "$out"
    exit 1
  fi
done
