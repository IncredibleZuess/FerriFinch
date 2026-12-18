# FerriFinch roadmap

[Native Rust alpha.3](https://github.com/IncredibleZuess/FerriFinch/releases/tag/v0.1.0-alpha.3) is available for the 8 MiB Cardputer-Adv with Cap LoRa-1262 and M5Launcher 3.1.0. [Integration PR #38](https://github.com/IncredibleZuess/FerriFinch/pull/38) combines the native components. The [hybrid alpha.1](https://github.com/IncredibleZuess/FerriFinch/releases/tag/v0.1.0-alpha.1) remains a reference. Their settings formats are incompatible.

**Next hardware milestone** — On a backed-up test board, verify installation and return to Launcher, then type a message and receive a reply from a stock Meshtastic radio without a phone or PC. Test BLE separately. Record the board, cap, firmware versions and observed results without keys or coordinates.

The native prerelease passed 142 Rust host checks, six packaging tests and six offline bridge tests. The public downloads matched the local build. Physical installation, RF, GNSS, pairing, audio and concurrent memory use remain unverified. Open checkboxes track acceptance, including hardware evidence where specified.

[Live checklist](https://github.com/IncredibleZuess/FerriFinch/issues/15) · [Milestones](https://github.com/IncredibleZuess/FerriFinch/milestones)

## [v0.1.0](https://github.com/IncredibleZuess/FerriFinch/milestone/1) · Standalone firmware

The [board firmware](firmware/README.md) uses esp-hal, Embassy and Espressif BLE controller libraries. The [SX1262 driver](crates/radio/README.md) uses embedded-hal commands. Relaying is disabled in the prerelease. The table lists the evidence needed for each issue.

| Work | Depends on | Evidence |
| --- | --- | --- |
| [#16 Boot a standalone Rust application on Cardputer-Adv](https://github.com/IncredibleZuess/FerriFinch/issues/16) | Independent | Cold boot, heartbeat and linked dependency list |
| [#17 Bound memory use and schedule concurrent firmware tasks](https://github.com/IncredibleZuess/FerriFinch/issues/17) | #16 | Bounded queues under load and measured stack peaks |
| [#18 Build a native display, keyboard and messaging interface](https://github.com/IncredibleZuess/FerriFinch/issues/18) | #16 | Compose, cancel and display a loopback message |
| [#19 Drive the SX1262 LoRa cap from Rust](https://github.com/IncredibleZuess/FerriFinch/issues/19) | #16 | Two-board packet exchange and timeout recovery |
| [#20 Implement Meshtastic packet encoding and channel security in Rust](https://github.com/IncredibleZuess/FerriFinch/issues/20) | Independent | Reference vectors, malformed inputs and encryption tests |
| [#21 Exchange and relay messages with stock Meshtastic radios](https://github.com/IncredibleZuess/FerriFinch/issues/21) | #17, #18, #19, #20 | Two-way text with a stock node and a three-radio relay |
| [#22 Implement the Meshtastic phone API and BLE service in Rust](https://github.com/IncredibleZuess/FerriFinch/issues/22) | #17, #20 | Configuration sync, reconnect and supported phone operations |
| [#23 Persist settings and package native firmware for M5Launcher](https://github.com/IncredibleZuess/FerriFinch/issues/23) | #16 | SD install, isolated settings, restart and launcher return |
| [#24 Read GNSS fixes and support opt-in position sharing](https://github.com/IncredibleZuess/FerriFinch/issues/24) | #16, #20 | Live fix, stale fix handling and opt-in sharing |
| [#25 Move progressive image send and receive onto the native firmware](https://github.com/IncredibleZuess/FerriFinch/issues/25) | #17, #18, #21 | FF1 pixel parity and board-to-board transfer without Python |

### Release checks

Verify radio interoperability and the phone API separately. Record tested firmware and client versions, supported features and gaps. Ordinary text and position updates should work in stock clients. FerriFinch displays its custom images on the device.

For each PR, check the linked acceptance criteria, run host tests and record a live result on the affected surface. Compare memory, latency or airtime with the same workload on the previous build. Record a budget before testing and investigate any overrun. Review user-facing changes on hardware before merging.

Run the following checks on the native build. Use the hybrid only for comparison. Keep the first stable release blocked until all P0 issues pass.

- **P0** [#1 Verify M5Launcher installation, return and update on Cardputer-Adv](https://github.com/IncredibleZuess/FerriFinch/issues/1)
- **P0** [#2 Test phone pairing and messaging with stock Meshtastic clients](https://github.com/IncredibleZuess/FerriFinch/issues/2)
- **P0** [#3 Verify progressive image transfer over two physical radios](https://github.com/IncredibleZuess/FerriFinch/issues/3)
- **P0** [#4 Measure heap headroom under concurrent BLE, GPS and image traffic](https://github.com/IncredibleZuess/FerriFinch/issues/4)
- **P0** [#5 Exercise storage failures and reset behavior without losing other apps](https://github.com/IncredibleZuess/FerriFinch/issues/5)
- **P1** [#6 Automate clean builds and verify release assets](https://github.com/IncredibleZuess/FerriFinch/issues/6)
- **P1** [#7 Document recovery and firmware compatibility from a hardware run](https://github.com/IncredibleZuess/FerriFinch/issues/7)

## [v0.2.0](https://github.com/IncredibleZuess/FerriFinch/milestone/2)

Improve image delivery on lossy links and use the native GNSS and display drivers for offline maps and external aircraft snapshots.

- **P1** [#8 Recover missing image passes and confirm delivery](https://github.com/IncredibleZuess/FerriFinch/issues/8)
- **P1** [#9 Protect in-progress images against replay and unwanted senders](https://github.com/IncredibleZuess/FerriFinch/issues/9)
- **P1** [#10 Show GNSS position and nearby nodes on an offline map](https://github.com/IncredibleZuess/FerriFinch/issues/10)
- **P2** [#11 Connect aircraft snapshots to a live external ADS-B feed](https://github.com/IncredibleZuess/FerriFinch/issues/11)
- **P2** [#12 Compare dithering and changed tiles for image updates](https://github.com/IncredibleZuess/FerriFinch/issues/12)

## [v0.3.0](https://github.com/IncredibleZuess/FerriFinch/milestone/3)

The preview supports one-second Pipit LPC10 notes and Robot36 reception. Codec2 remains a comparison experiment. Measure intelligibility, memory and airtime on real boards.

- **P1** [#13 Prototype short Codec2 voice notes on the Cardputer](https://github.com/IncredibleZuess/FerriFinch/issues/13)
- **P2** [#14 Decode Robot36 SSTV locally and send a thumbnail](https://github.com/IncredibleZuess/FerriFinch/issues/14)

Use the linked issues for current status and acceptance criteria. Add test evidence to the issue and link the pull request that resolves it.
