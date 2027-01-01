#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# windows-vm.sh — a fresh Windows 10 with grind in it (doc/windows-shell.md, "A Windows of its own").
#
#   scripts/windows-vm.sh install Win10.iso     # once: Windows installs itself, nobody clicks
#   scripts/windows-vm.sh start [PROGRAM]       # a clean Windows with the newest release, or with a
#                                               #   grind-win32.exe or .msi of your own
#   scripts/windows-vm.sh run DIR OUT           # play DIR's run.ps1 in a clean Windows, with no
#                                               #   network; what it writes to -Out lands in OUT
#   scripts/windows-vm.sh stop                  # switch it off without asking Windows
#   scripts/windows-vm.sh remove                # the installed Windows and everything beside it
#
# Every start is a first start: the machine writes to a copy that libvirt deletes when it stops.
# It lives in the user's own libvirt session, where Boxes shows it, and in
# ~/.local/share/grind-windows-vm (GRIND_WINDOWS_VM names another folder).

set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
guest=$root/scripts/windows-vm
state=${GRIND_WINDOWS_VM:-${XDG_DATA_HOME:-$HOME/.local/share}/grind-windows-vm}
base=$state/base.qcow2
said=$state/said.txt
machine=grind-windows
uuid=6b1f5c1e-7d0a-4c55-9a58-6772696e6477
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

die() { echo "windows-vm: $*" >&2; exit 1; }
session() { virsh --quiet --connect qemu:///session "$@"; }
runs() { session list --name | grep -qx "$machine"; }
# Boxes keeps the machine it shows, which would be left there with nothing behind it.
forget() { ! session list --all --name | grep -qx "$machine" || session undefine "$machine"; }

needs() {
    local pair missing=()
    for pair in "$@"; do
        command -v "${pair%%:*}" >/dev/null || missing+=("${pair#*:}")
    done
    [ ${#missing[@]} = 0 ] || die "missing: sudo dnf install ${missing[*]}"
    [ -w /dev/kvm ] || die "no access to /dev/kvm, without which Windows would take hours"
}

# cd FILE DIR: what is in DIR as a CD
cd_of() { genisoimage -quiet -iso-level 4 -joliet -joliet-long -rational-rock -volid GRIND -output "$1" "$2"; }

cdrom() {
    echo "<disk type='file' device='cdrom'><driver name='qemu' type='raw'/>
          <source file='$1'/><target dev='$2' bus='sata'/><readonly/></disk>"
}

# boot DEVICES DISK-OPTION: the machine, with DEVICES added. Only hardware Windows 10 has drivers
# for. The disk comes first, so an empty one falls through to the installer's CD and a written
# one does not ask about it.
boot() {
    runs && die "it is running already; shut it down, or: scripts/windows-vm.sh stop"
    : >"$said"
    cat >"$work/machine.xml" <<XML
<domain type='kvm'>
  <name>$machine</name>
  <uuid>$uuid</uuid>
  <title>Windows for grind</title>
  <memory unit='GiB'>4</memory>
  <vcpu>4</vcpu>
  <os><type arch='x86_64' machine='q35'>hvm</type><boot dev='hd'/><boot dev='cdrom'/></os>
  <features><acpi/><apic/><hyperv><relaxed state='on'/><vapic state='on'/><spinlocks state='on' retries='8191'/></hyperv></features>
  <cpu mode='host-passthrough'><topology sockets='1' cores='4' threads='1'/></cpu>
  <clock offset='localtime'><timer name='hypervclock' present='yes'/><timer name='hpet' present='no'/></clock>
  <on_poweroff>destroy</on_poweroff><on_reboot>restart</on_reboot><on_crash>destroy</on_crash>
  <devices>
    <disk type='file' device='disk'><driver name='qemu' type='qcow2' cache='unsafe' discard='unmap'/>
      <source file='$base'/><target dev='sda' bus='sata'/>$2</disk>
    $1
    <controller type='usb' model='qemu-xhci'/>
    <input type='tablet' bus='usb'/>
    <serial type='file'><source path='$said'/><target port='0'/></serial>
    <graphics type='spice'><listen type='none'/></graphics>
    <video><model type='vga' vram='16384'><resolution x='1280' y='800'/></model></video>
  </devices>
</domain>
XML
    forget
    session create "$work/machine.xml" >/dev/null
}

# finish MINUTES: wait until Windows has shut itself down, saying what its script says, and fail
# unless that ended well. Left running too long, it is photographed and switched off.
finish() {
    local end=$((SECONDS + $1 * 60)) follow
    tail -n +1 -F "$said" 2>/dev/null &
    follow=$!
    while runs; do
        if [ $SECONDS -gt $end ]; then
            session screenshot "$machine" "$state/stuck.ppm" >/dev/null || true
            session destroy "$machine" >/dev/null || true
            kill $follow
            die "not finished after $1 minutes; its screen is in $state/stuck.ppm"
        fi
        sleep 1
    done
    sleep 0.5
    kill $follow
    forget
    tr -d '\r' <"$said" | grep -qx finished || die "Windows stopped before it was done"
}

install_windows() {
    local iso language answer begun=$SECONDS
    needs virsh:libvirt-client qemu-img:qemu-img genisoimage:genisoimage 7z:7zip
    [ -f "${1:-}" ] || die "usage: $0 install Win10.iso"
    iso=$(realpath "$1")
    [ ! -e "$base" ] || die "there is one already; scripts/windows-vm.sh remove takes it away"
    runs && die "it is running already"
    language=$(7z e -so "$iso" sources/lang.ini 2>/dev/null | tr -d '\r' |
        sed -n '/Available UI Languages/,/^$/s/^\([a-zA-Z-]*\) *=.*/\1/p' | head -1)
    [ -n "$language" ] || die "$iso is no Windows installation ISO"

    echo "An unattended installation accepts Microsoft's licence terms for Windows in your name."
    echo "They are at https://www.microsoft.com/useterms. Windows is installed without a product key."
    read -rp "Do you accept them? Type yes: " answer || true
    [ "$answer" = yes ] || die "not installed"

    mkdir -p "$state" "$work/cd"
    sed "s/LANGUAGE/$language/" "$guest/autounattend.xml" >"$work/cd/autounattend.xml"
    cp "$guest/base.ps1" "$work/cd/"
    cd_of "$state/answers.iso" "$work/cd"
    base=$state/installing.qcow2
    rm -f "$base"
    qemu-img create -q -f qcow2 "$base" 40G
    boot "$(cdrom "$iso" sdb)$(cdrom "$state/answers.iso" sdc)" ""
    echo "Windows installs itself; that takes a while. Boxes shows it, and nothing needs clicking."
    finish 90
    mv "$base" "$state/base.qcow2"
    rm "$state/answers.iso"
    echo "installed in $(((SECONDS - begun) / 60)) minutes, $(du -h "$state/base.qcow2" | cut -f1)"
}

installed() {
    needs virsh:libvirt-client genisoimage:genisoimage
    [ -e "$base" ] || die "no Windows yet: scripts/windows-vm.sh install Win10.iso"
}

start() {
    local program=${1:-} tag
    installed
    if [ -z "$program" ]; then
        command -v gh >/dev/null || die "the newest release comes with gh: sudo dnf install gh"
        tag=$(gh release view --repo fwilhe2/grind --json tagName --jq .tagName)
        program=$state/grind-${tag#v}-x86_64.msi
        if [ ! -e "$program" ]; then
            rm -f "$state"/grind-*.msi
            gh release download "$tag" --repo fwilhe2/grind --pattern "${program##*/}" --dir "$state"
        fi
    fi
    case $program in *.msi | *.exe) [ -f "$program" ] || die "no $program" ;; *) die "$program is no .msi or .exe" ;; esac
    mkdir -p "$work/cd/program" "$work/cd/samples"
    cp "$program" "$work/cd/program/"
    cp "$root"/examples/{tapes/trip.fods,loc/loc.fods,letters/brief-din5008.fodt} "$work/cd/samples/"
    cp "$guest/start.ps1" "$work/cd/logon.ps1"
    runs && die "it is running already; shut it down, or: scripts/windows-vm.sh stop"
    cd_of "$state/grind.iso" "$work/cd"
    boot "$(cdrom "$state/grind.iso" sdb)<interface type='user'><model type='e1000e'/></interface>" "<transient/>"
    echo "starting; grind is installed a moment after the desktop shows"
    gnome-boxes --open-uuid "$uuid" >/dev/null 2>&1 &
}

run() {
    local out=$2
    [ -f "$1/run.ps1" ] || die "no run.ps1 in $1"
    installed
    needs mkfs.vfat:dosfstools mcopy:mtools
    runs && die "it is running already; shut it down, or: scripts/windows-vm.sh stop"
    mkdir -p "$work/cd" "$out"
    cp -r "$1" "$work/cd/files"
    cp "$guest/run.ps1" "$work/cd/logon.ps1"
    cd_of "$state/grind.iso" "$work/cd"
    rm -f "$state/out.img"
    truncate -s 1G "$state/out.img"
    mkfs.vfat -F 32 -n GRINDOUT "$state/out.img" >/dev/null
    boot "$(cdrom "$state/grind.iso" sdb)<disk type='file' device='disk'><driver name='qemu' type='raw'/>
        <source file='$state/out.img'/><target dev='sdc' bus='usb' removable='on'/></disk>" "<transient/>"
    finish 10
    mcopy -i "$state/out.img" -s -n -o '::*' "$out/"
    rm -rf "$state/out.img" "$out/System Volume Information"
}

case ${1:-} in
    install) install_windows "${2:-}" ;;
    start) start "${2:-}" ;;
    run) [ $# = 3 ] || die "usage: $0 run DIR OUT"; run "$2" "$3" ;;
    stop) ! runs || session destroy "$machine" ;;
    remove)
        ! runs || session destroy "$machine"
        forget
        rm -f "$state"/{base,installing}.qcow2* "$state"/{answers,grind}.iso "$state"/grind-*.msi \
            "$state"/{out.img,said.txt,stuck.ppm}
        [ ! -d "$state" ] || rmdir "$state"
        ;;
    *) sed -n '8,15s/^# \{0,1\}//p' "$0" >&2; exit 2 ;;
esac
