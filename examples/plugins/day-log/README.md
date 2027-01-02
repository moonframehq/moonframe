# Day Log

Writes down what another plugin says happened, in the panel on the right. For
the starter app and [Simple](../../../apps/simple). It is the other half of
[Cups](../cups): it follows the stream `cups/cup`, and knows nothing else of it.

From a checkout of this repository:

```sh
moonframe --profile simple mod link examples/plugins/cups
moonframe --profile simple mod link examples/plugins/day-log
```

- The first time, it reads what Cups published before it was there.
- With Day Log off, Cups goes on. Turn it on again and it reads the rest, in
  order.
- It acknowledges an event once it has written it down, and skips one it hears
  twice.

It reaches nothing outside the app. See [Events](../../../docs/plugins.md#events).
