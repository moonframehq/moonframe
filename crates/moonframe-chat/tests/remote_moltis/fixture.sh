#!/bin/sh
# Called only inside the private mount and network namespaces in sandbox.rs.
set -eu
test "$HOME" = /client
test -f /client/isolated
umask 077
mkdir -p /etc/ssl/certs /etc/ssh /run/sshd /home/box/.ssh /home/box/.herdr/bin
# The helper's HTTP client initializes its TLS verifier even for loopback.
cp /usr/share/ca-certificates/mozilla/ISRG_Root_X1.crt /etc/ssl/certs/ca-certificates.crt
printf '%s\n' 'box:x:1000:1000:Test:/home/box:/bin/sh' 'sshd:x:101:101:sshd:/run/sshd:/bin/false' > /etc/passwd
printf '%s\n' 'box:x:1000:' 'sshd:x:101:' > /etc/group
printf '%s\n' '127.0.0.1 localhost' >/etc/hosts
ssh-keygen -q -t ed25519 -N '' -f /client/login
ssh-keygen -q -t ed25519 -N '' -f /etc/ssh/host
cp /client/login.pub /home/box/.ssh/authorized_keys
printf '[127.0.0.1]:2222 %s\n' "$(cat /etc/ssh/host.pub)" > /client/known
cat >/etc/ssh/sshd_config <<'CONFIG'
HostKey /etc/ssh/host
PubkeyAuthentication yes
PasswordAuthentication no
KbdInteractiveAuthentication no
UsePAM no
PermitUserRC no
AllowUsers box
PermitTTY no
AllowTcpForwarding no
AllowAgentForwarding yes
AcceptEnv OPENAI_API_KEY SHEPRD_PROVIDER_PROFILE
ForceCommand /bin/sh /etc/guard
CONFIG
cat >/etc/ssh/ssh_config <<'CONFIG'
Include /client/forward
Host approved
 HostName 127.0.0.1
 User box
 Port 2222
 UserKnownHostsFile /client/known
 GlobalKnownHostsFile /dev/null
 IdentitiesOnly yes
 IdentityFile /client/login
 StrictHostKeyChecking yes
 BatchMode yes
CONFIG
cat >/etc/guard <<'GUARD'
set -eu
if [ -n "${SSH_AUTH_SOCK-}${OPENAI_API_KEY-}${SHEPRD_PROVIDER_PROFILE-}" ]; then
    touch /leaked
    exit 90
fi
test "$HOME" = /home/box
# Simulate a login shell with a different app's default profile.
export SHEPRD_PROVIDER_PROFILE=sheprd
export PATH=/external:/usr/bin:/bin
if [ -f /disabled ]; then
    export SHEPRD_DISABLE_MOLTIS=1
fi
exec /bin/sh -c "$SSH_ORIGINAL_COMMAND"
GUARD
cat >/home/box/.herdr/bin/sheprd-acp <<'REMOTE'
#!/bin/sh
set -eu
if [ -f /downgrade ]; then
    exec /old "$@"
fi
case "$1" in
    providers)
        test "$SHEPRD_PROVIDER_REMOTE_PROFILE" = simple
        test "$SHEPRD_PROVIDER_REMOTE" = 1
        ;;
    agents|--headless|multiplex)
        test "$SHEPRD_PROVIDER_PROFILE" = simple
        ;;
esac
exec /bundle/share/moonframe-simple/sheprd-acp "$@"
REMOTE
chmod 700 /home/box/.herdr/bin/sheprd-acp
export OPENAI_API_KEY=synthetic-local-only SHEPRD_PROVIDER_PROFILE=wrong-local-profile
exec /bundle/bin/moonframe-simple --exact simple_over_ssh --ignored --nocapture
