#!/usr/bin/env bash
set -euo pipefail

# Hyprland removable device picker using storagectl + jq + wofi/rofi.
# Bind in hyprland.conf:
#   bind = $mainMod, D, exec, /path/to/hyprland-picker.sh

if command -v foldblock-cli >/dev/null 2>&1; then
  STORAGE_CTL="foldblock-cli"
elif command -v storagemgr >/dev/null 2>&1; then
  STORAGE_CTL="storagemgr"
elif [[ -x "$HOME/.local/bin/storagectl" ]]; then
  STORAGE_CTL="$HOME/.local/bin/storagectl"
else
  notify-send -u critical "Foldblock" "Missing required binary: foldblock-cli, storagemgr, or ~/.local/bin/storagectl" || true
  exit 1
fi

if ! command -v jq >/dev/null 2>&1; then
  notify-send -u critical "storagectl" "Missing required dependency: jq" || true
  exit 1
fi

if command -v wofi >/dev/null 2>&1; then
  PICKER=(wofi --dmenu --prompt "Removable Storage")
elif command -v rofi >/dev/null 2>&1; then
  PICKER=(rofi -dmenu -p "Removable Storage")
else
  notify-send -u critical "storagectl" "Install wofi or rofi to use the device picker" || true
  exit 1
fi

DEVICES_JSON="$("$STORAGE_CTL" device list --removable --json)"

ENTRIES="$(echo "$DEVICES_JSON" | jq -r '
  .data[] |
  (.. | objects | select(.path? and (.fstype != null or .dev_type == "disk"))) |
  "\(.path)\t\(.fstype // .dev_type)\t\(.label // .model // "-")\t\(.mountpoints | join(","))"
')"

if [[ -z "$ENTRIES" ]]; then
  notify-send "storagectl" "No removable storage devices detected" || true
  exit 0
fi

SELECTED="$(echo "$ENTRIES" | "${PICKER[@]}")"
[[ -z "$SELECTED" ]] && exit 0

DEV_PATH="$(echo "$SELECTED" | cut -f1)"
FSTYPE="$(echo "$SELECTED" | cut -f2)"
MOUNTPOINTS="$(echo "$SELECTED" | cut -f4)"

ACTIONS="Mount\nUnmount\nEject"
if [[ "$FSTYPE" == "crypto_LUKS" ]]; then
  ACTIONS="Unlock\nLock\nMount\nUnmount\nEject"
elif [[ -n "$MOUNTPOINTS" ]]; then
  ACTIONS="Unmount\nEject\nMount"
fi

ACTION="$(printf "%b" "$ACTIONS" | "${PICKER[@]}")"
[[ -z "$ACTION" ]] && exit 0

case "$ACTION" in
  Mount)
    OUT="$("$STORAGE_CTL" device mount "$DEV_PATH" 2>&1)"
    notify-send "storagectl" "$OUT" || true
    ;;
  Unmount)
    "$STORAGE_CTL" device unmount "$DEV_PATH"
    notify-send "storagectl" "Unmounted $DEV_PATH" || true
    ;;
  Eject)
    "$STORAGE_CTL" device eject "$DEV_PATH"
    notify-send "storagectl" "Ejected $DEV_PATH safely" || true
    ;;
  Lock)
    "$STORAGE_CTL" device lock "$DEV_PATH"
    notify-send "storagectl" "Locked $DEV_PATH" || true
    ;;
  Unlock)
    if command -v wofi >/dev/null 2>&1; then
      PASS="$(wofi --dmenu --password --prompt "LUKS Passphrase for $DEV_PATH")"
    else
      PASS="$(rofi -dmenu -password -p "LUKS Passphrase for $DEV_PATH")"
    fi
    [[ -z "$PASS" ]] && exit 0
    printf '%s' "$PASS" | "$STORAGE_CTL" device unlock "$DEV_PATH"
    notify-send "storagectl" "Unlocked $DEV_PATH" || true
    ;;
esac
