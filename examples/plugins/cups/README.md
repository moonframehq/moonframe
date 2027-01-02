# Cups

Counts the cups you drink today, in the status line. For the starter app and
[Simple](../../../apps/simple). It is one half of an example: [Day Log](../day-log),
written as another author would, writes down what this one publishes.

From a checkout of this repository:

```sh
moonframe --profile simple mod link examples/plugins/cups
moonframe --profile simple mod link examples/plugins/day-log
```

Each click publishes an event on the stream `cups/cup`:

| Field of `data` | Holds |
|---|---|
| `day` | days from 1970-01-01, as `app.clock.day` counts them |
| `count` | which cup of that day it is |

It keeps an event until it is on disk and sends it again otherwise, under the
same key. Any plugin may follow the stream. It reaches nothing outside the app.
