# Sourced only by guest PID 1. Refuse to run a disposable desktop by accident.
case " $cmdline " in
    *" meridian.m10=1 "*) ;;
    *) finish "missing desktop flag" ;;
esac
modprobe virtio_blk || finish "virtio block driver"
modprobe ext4 || finish "ext4 driver"
udevadm settle --timeout="$settle" || finish "disk discovery"
[ -b /dev/vda ] || finish "missing home disk"
[ "$(blkid -s LABEL -o value /dev/vda)" = MeridianHome ] || finish "unexpected home disk"
home=/home/meridian
mount -t ext4 -o nosuid,nodev,noexec /dev/vda "$home" || finish "mount home"
home_mounted=yes
chown 1000:1000 "$home" && chmod 0700 "$home" || finish "home permissions"
echo "M10 HOME"
