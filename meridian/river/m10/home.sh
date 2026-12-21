# Sourced only by guest PID 1. Refuse to run a disposable desktop by accident.
case " $cmdline " in
    *" meridian.m10=1 "*) ;;
    *) finish "missing desktop flag" ;;
esac
modprobe virtio_blk || finish "virtio block driver"
modprobe ext4 || finish "ext4 driver"
remaining=100
while [ ! -b /dev/vda ]; do
    [ "$remaining" -gt 0 ] || finish "missing home disk"
    remaining=$((remaining - 1))
    sleep 0.1
done
[ "$(blkid -s LABEL -o value /dev/vda)" = MeridianHome ] || finish "unexpected home disk"
home=/home/meridian
mount -t ext4 -o nosuid,nodev,noexec /dev/vda "$home" || finish "mount home"
home_mounted=yes
chown 1000:1000 "$home" && chmod 0700 "$home" || finish "home permissions"
echo "M10 HOME"
