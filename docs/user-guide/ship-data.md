# Ship data over the video

On a vessel, the console can show the ship's own readings over each camera: GPS date and time, roll and pitch,
yaw and heave, wind on deck, heading and speed, and air pressure and temperature. They come from the ship's
sensors as **NMEA 0183** sentences, over UDP, TCP or a serial line.

![Ship data on the Live page](img/23-ship-data.jpg)

*Simulated sensors and synthetic video. The smoke tiles are false detections of the under-trained test model.*

VisionGuard360 only **reads** the sensors. The readings are information for people: no rule uses them.

- [What is shown](#what-is-shown)
- [NO DATA](#no-data)
- [Connecting the sensors](#connecting-the-sensors)
- [Choosing what is shown](#choosing-what-is-shown)
- [Matching readings to frames](#matching-readings-to-frames)
- [Evidence clips](#evidence-clips)
- [Trying it without a ship](#trying-it-without-a-ship)
- [Commissioning checks](#commissioning-checks)

## What is shown

| on the video | sentences read | shown as |
|---|---|---|
| GPS time (UTC) | ZDA, RMC | date and time at the frame |
| Roll / pitch | XDR (`ROLL`, `PTCH` or `PITCH`) | degrees; + is starboard down, bow up |
| Yaw / heave | XDR (`YAW`, `HEAV` or `HEAVE`) | degrees; metres, + is up |
| Wind on deck | MWV with `R` | knots, and the angle from the bow to starboard or port |
| (or true wind) | MWD | knots, and the direction it comes from |
| Heading / speed | HDT; VTG, RMC | degrees true; knots over ground |
| Pressure / air | MDA, or XDR (`BARO`; `AIRT` or `TEMPAIR`) | hPa; °C |

Speed through the water (VBW) is read too, and is in `GET /api/ship` and the clip manifests, not on the video.
Other sentences on the same link are ignored. Motion sensors often send a maker's own sentence instead of XDR
(such as `$PASHR`): those are **not** read. Set the sensor to send XDR.

**Live → Ship data → show over the video** hides or shows the strip in this browser. It covers the bottom edge of
the picture, so hide it when you need to see what is there.

## NO DATA

A reading is shown only while it is fresh: up to 1 s for roll, pitch, yaw, heave and heading, and 3 s for the
rest. After that the strip says **NO DATA**: an old number that looks live is worse than none. (A
[site signal](site-signals.md#fail-safe) does the opposite and counts as energised when stale, because it arms
zones.)

These sentences are thrown away and counted as rejected:

- a checksum that does not match;
- a value outside what is possible (a heading of 361°);
- a unit that is not understood (roll in radians).

A value its sensor flags as not valid is not shown either. If the picture itself stops for 5 s, the strip says
**NO NEW FRAME**: its readings belong to the picture still shown.

## Connecting the sensors

One `[[nmea]]` per link in site.toml. Several sensors may share a link:

```toml
# a multiplexer, or a voyage data network, that sends UDP
[[nmea]]
name = "bridge"
source = "udp"
listen = "0.0.0.0:10110"
# multicast = "239.192.0.1"       # also join this group (IEC 61162-450 datagrams are understood)
allow = ["192.168.20.5"]          # accept only these senders; anyone on the network can send UDP

# a serial-to-Ethernet server
[[nmea]]
name = "weather"
source = "tcp"
host = "192.168.20.9:4001"

# a sensor on an RS-422 adapter (8 data bits, no parity, 1 stop bit)
[[nmea]]
name = "gyro"
source = "serial"
device = "/dev/ttyUSB0"
baud = 4800                       # 38400 for high-speed sensors
```

A link that fails is tried again on its own. **Live → Ship data** lists each link with its last sentence, its
counts, and what is wrong with it; hover over a link for the last rejected sentence.

## Choosing what is shown

`[ship]` is optional. Without it, every camera of the site shows ship data.

```toml
[ship]
cameras = ["BOW", "CRANE-DECK"]   # default: all
wind = "relative"                 # as felt on deck; or "true"
max_age_s = 3.0                   # oldest reading shown
motion_max_age_s = 1.0            # the same for roll, pitch, yaw, heave and heading
video_delay_ms = 0                # see "Matching readings to frames"
flip = ["roll"]                   # a sensor whose sign is the other way round

[ship.only]                       # take a value from one sentence, where several sensors send it
heading = "HEHDT"                 # the gyrocompass, not the GPS compass (GPHDT)

[ship.xdr]                        # the transducer names your sensor uses
"ROLL#MRU1" = "roll"
```

**If two sensors send the same value, name one in `[ship.only]`.** Otherwise the newest is shown, and the number
jumps between them.

## Matching readings to frames

Every sentence is stamped when its last byte arrives. A frame shows, for each value, the newest reading that had
arrived when the server took the frame. It never shows a later one. GPS time is carried forward from its last
sentence to the frame.

Frames reach the server late: the camera encodes them and the network carries them. Measure that delay and set
`video_delay_ms`, and the frame gets the readings from when it was *filmed*. To measure it, point the camera at a
clock that shows seconds and compare it with the server's clock when the frame appears. Left at 0, the readings
are newer than the picture by that delay. For roll on a lively ship, half a second can be a couple of degrees.

The choice of reading is proved in `proofs/ShipData.lean`: a shown reading was received, had arrived by the
frame's time, is the newest such reading and is not too old. The same file proves that changing any one character
of a sentence changes its checksum. Several changes can cancel out, which is rare: the bench test takes no
reading from 99.99 % of sentences with 1 to 4 damaged characters (MCC 0.9999).

## Evidence clips

- Every frame in a [clip's](evidence-clips.md) `manifest.json` carries the readings it showed, sealed with the clip.
- The exported clip's `play.html` prints them under each frame.
- The pictures themselves are never drawn on.
- The alert's evidence record carries the readings of the alert frame.

## Trying it without a ship

`nmea-sim` sends simulated sensors over UDP:

```bash
cargo run -p vg360-nmea --bin nmea-sim -- 127.0.0.1:10110 --damage 0.03 --no-wind 20:32
```

It damages 3 % of the sentences, and unplugs the wind sensor from 20 to 32 s into every minute. The numbers are made
up: never leave it running against a console that people work with.

## Commissioning checks

1. Compare every value with the bridge's own display.
2. Check the signs of roll, pitch and heave against the sensor's manual or a known movement. Makers differ.
3. Unplug each sensor in turn: its readings must turn to **NO DATA**.
4. Measure the video delay of one camera of each kind, and set `video_delay_ms`.
