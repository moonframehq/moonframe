# Tailscale for Simple

Enable **Tailscale** in Simple’s Plugins settings. Hover over the nine dots
in the status line for connection status. Click for the connection switch
and click the address to copy it. Disconnecting affects the whole device,
including any remote sessions using Tailscale.

This plugin uses the `tailscale` feature of the Moonframe app. It connects
to the local daemon over `/var/run/tailscale/tailscaled.sock` on Linux or
`/var/run/tailscaled.socket` with open-source tailscaled on macOS. It does
not support Windows or the macOS GUI clients’ private transports.

Sign in using Tailscale first. The switch needs permission to change the
daemon’s preferences. It only changes `WantRunning`, preserving other
settings. If the daemon stops, start it again and click **Retry**.

The provider listens for state changes over LocalAPI on Moonframe’s shared
runtime. It publishes only status, the connected device’s Tailscale IP and
any action or error state. No CLI process or API key is needed.
