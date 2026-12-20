# M09 guest init

Install [init](init) as root-owned `/init` **mode 0755** in the gzip-compressed
newc initramfs. Include BusyBox at `/bin/busybox`, the matching linux-virt
modules and their dependency indexes, and the eudev input rules. Use the
Alpine `meridian` account and group (1000:1000). Keep `/var/run` linked to
`/run` for seatd.

Boot the isolated QEMU arm64 guest with `rdinit=/init meridian.lab=1 console=ttyAMA0`
and a virtio GPU and keyboard. Only PID 1 can proceed. Procfs is mounted
if needed to read the flag. Without it, init refuses to start services or
issue a poweroff. There is no login or rescue shell.

After a 10-second eudev settle limit, init polls for up to 100 sleeps of
100 ms for a live seatd socket, DRM card and eudev-classified keyboard.
Seatd runs without VT binding. Python runs from `/opt/meridian` as the lab
user with a private 0700 runtime directory and no inherited display.
The session owns `M09 READY` and `M09 INPUT` and its own lifetime.
On exit, PID 1 terminates all remaining guest processes, syncs and prints
`M09 POWEROFF` for status zero or `M09 FAIL <reason>` for failure before
forcing poweroff. Boot progress uses `M09 BOOT` on the serial console.
