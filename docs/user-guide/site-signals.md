# Site signals and equipment gating

A zone can be **armed only while its equipment runs**: the drop zone under the pipe-handling crane while pipe
handling is on, the drawworks zone while the drawworks turns. The equipment state comes from the rig's control
system, read over **Modbus RTU, Modbus TCP or MQTT** (plan task B1). Operators can still set signals by hand
(`POST /api/signals`), and both feed the same path.

VisionGuard360 only **reads** the control system. It never writes a coil or a register. A signal can only arm a
zone or keep it armed: it is not an interlock and never stops equipment.

- [Fail-safe](#fail-safe)
- [Declaring signals](#declaring-signals)
- [Gating zones](#gating-zones)
- [What the console shows](#what-the-console-shows)
- [Bench test](#bench-test)

## Fail-safe

A signal counts as **energised** (its zones armed) when:

- its last reading says on, or
- it has **no reading younger than its `timeout_s`**: never read since start, a dead link, a device answering
  with errors, or an MQTT publisher that went quiet.

Losing the link therefore never disarms a hazard zone. A zone goes unarmed only on a fresh, good reading that
says the equipment is off. An MQTT payload that is neither an on value nor an off value is an error, not "off".

## Declaring signals

One `[[signal]]` per signal in site.toml:

```toml
# a Waveshare digital-input module (or an FX3U PLC) on Modbus TCP
[[signal]]
name = "pipe-handling"
source = "modbus-tcp"
host = "192.168.10.20:502"
unit = 1
table = "discrete"        # coil | discrete | holding | input
address = 3               # zero-based
poll_ms = 100             # keep well under the camera frame period
timeout_s = 2.0           # an older reading counts as energised

# a holding register on an RS-485 line (USB adapter)
[[signal]]
name = "hook-load"
source = "modbus-rtu"
device = "/dev/ttyUSB0"
baud = 9600
parity = "even"           # none (2 stop bits) | even | odd
unit = 7
table = "holding"
address = 10
on = ">= 500"             # nonzero | >= N | > N | == N | != N | < N | <= N | bit N
invert = false            # true for a normally-closed contact

# an MQTT topic (the publisher must publish more often than timeout_s, or retain and repeat)
[[signal]]
name = "drawworks"
source = "mqtt"
broker = "192.168.10.5:1883"
topic = "rig7/drawworks/running"
json_pointer = "/running" # for JSON payloads; plain payloads: payload_on / payload_off
timeout_s = 10.0
user = "vg360"
password_env = "VG360_MQTT_PASSWORD"

# set by operators through POST /api/signals, no reader
manual_signals = ["crane-lift"]
```

All signals on one serial line must use the same baud rate and parity. They are polled in turn on one
connection.

## Gating zones

- **Rig Twin zones:** add `"active_when": "pipe-handling"` to the zone in the twin JSON.
- **Image zones in site.toml:**

  ```toml
  [[camera.zone]]
  id = "DROP-1"
  noun = "drop-zone"
  poly = [[420, 120], [760, 120], [760, 440], [420, 440]]
  active_when = "pipe-handling"
  ```

- **Zones drawn on a calibration's GA drawing:** `[zone_signals]` in site.toml, `DROP-1 = "pipe-handling"`.

While the signal is not energised, the zone is left out of the frame entirely: no `in` or `near` fact names it,
so none of its rules can fire. The site file and the console's twin apply **refuse** an `active_when` that
names an undeclared signal. A misspelt name would otherwise leave the zone disarmed for good.

**How fast:** readers poll every `poll_ms` (100 ms by default), and the next frame the server analyses uses the
new state. The time from an input changing to the zone arming is about the poll interval plus one analysed-frame
interval.

## What the console shows

`GET /api/signals` (viewer) returns:

- `manual`: the signals operators set;
- `field`: every control-system signal, with its state (`on`, `off`, `stale`, `never read`), raw value, the age
  of its reading, its timeout and its last error;
- `energised`: the signals the rules and zone gates see now.

Every change of the energised set is logged as `signals-changed` (camera `site`) with the field states.

## Bench test

The `signals-bench` CI job runs the readers against simulated devices on the runner:

- a Modbus TCP server;
- a Modbus RTU slave on a pseudo-terminal (the same termios code path as a USB RS-485 adapter);
- an MQTT broker.

For each, it toggles inputs and requires the board to follow within one frame period at 5 fps (measured: 30 to
52 ms). It then stops the device and requires the signal to count as energised once its reading is older than
the timeout. Before each site release, repeat this on the physical bench kit (Waveshare DI module, FX3U PLC) and
check that toggling an input arms and disarms the zone on the console.
