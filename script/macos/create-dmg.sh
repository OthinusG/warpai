#!/bin/sh
set -eu

test "$#" -eq 3 || { echo 'Usage: create-dmg.sh SOURCE OUTPUT VOLUME' >&2; exit 2; }
test -f "$1/.VolumeIcon.icns"
image_workspace=$(mktemp -d)
image_device=
image_mounted=0
detach_image() {
    # Finder and indexing can briefly hold a newly mounted image open. The
    # mountpoint can disappear while the backing device is still attached, so
    # retry against the exact device captured from this attach operation.
    detach_attempt=0
    while :; do
        if [ -n "$image_device" ]; then
            hdiutil detach "$image_device" && break
        else
            hdiutil detach "$image_workspace/mount" && break
        fi
        detach_attempt=$((detach_attempt + 1))
        if [ "$detach_attempt" -ge 5 ]; then
            if [ -n "$image_device" ]; then
                hdiutil detach "$image_device" -force
            else
                hdiutil detach "$image_workspace/mount" -force
            fi
            break
        fi
        sleep 2
    done
    image_mounted=0
}
cleanup() {
    if [ "$image_mounted" -eq 1 ]; then
        detach_image >/dev/null 2>&1 || return
    fi
    rm -rf "$image_workspace"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

hdiutil create -volname "$3" -srcfolder "$1" -ov -format UDRW "$image_workspace/raw.dmg"
mkdir "$image_workspace/mount"
attach_output=$(hdiutil attach "$image_workspace/raw.dmg" -nobrowse -mountpoint "$image_workspace/mount")
printf '%s\n' "$attach_output"
image_device=$(printf '%s\n' "$attach_output" | awk '/^\/dev\/disk[0-9]+[[:space:]]/ { print $1; exit }')
image_mounted=1
# Source-folder Finder flags do not become disk-volume flags.
xcrun SetFile -a C "$image_workspace/mount"
test "$(xcrun GetFileInfo -aC "$image_workspace/mount")" -eq 1
sync
detach_image
hdiutil convert "$image_workspace/raw.dmg" -format UDZO -ov -o "$2"
