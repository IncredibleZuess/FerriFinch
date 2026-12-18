# FerriFinch roadmap

The M5Launcher alpha is ready for bench testing. Start with a backed-up Cardputer-Adv and a second radio. Keep the stable release blocked until the five P0 checks pass.

[Live issue tracker](https://github.com/IncredibleZuess/FerriFinch/issues) · [Milestones](https://github.com/IncredibleZuess/FerriFinch/milestones)

## [v0.1.0](https://github.com/IncredibleZuess/FerriFinch/milestone/1)

Verify installation, radio interoperability and resource use on real hardware before the first stable release.

- **P0** [#1 Verify M5Launcher installation, return and update on Cardputer-Adv](https://github.com/IncredibleZuess/FerriFinch/issues/1)
- **P0** [#2 Test phone pairing and messaging with stock Meshtastic clients](https://github.com/IncredibleZuess/FerriFinch/issues/2)
- **P0** [#3 Verify progressive image transfer over two physical radios](https://github.com/IncredibleZuess/FerriFinch/issues/3)
- **P0** [#4 Measure heap headroom under concurrent BLE, GPS and image traffic](https://github.com/IncredibleZuess/FerriFinch/issues/4)
- **P0** [#5 Exercise storage failures and reset behavior without losing other apps](https://github.com/IncredibleZuess/FerriFinch/issues/5)
- **P1** [#6 Automate clean builds and verify release assets](https://github.com/IncredibleZuess/FerriFinch/issues/6)
- **P1** [#7 Document recovery and firmware compatibility from a hardware run](https://github.com/IncredibleZuess/FerriFinch/issues/7)

## [v0.2.0](https://github.com/IncredibleZuess/FerriFinch/milestone/2)

Make image delivery reliable on lossy links and add useful map views.

- **P1** [#8 Recover missing image passes and confirm delivery](https://github.com/IncredibleZuess/FerriFinch/issues/8)
- **P1** [#9 Protect in-progress images against replay and unwanted senders](https://github.com/IncredibleZuess/FerriFinch/issues/9)
- **P1** [#10 Show GNSS position and nearby nodes on an offline map](https://github.com/IncredibleZuess/FerriFinch/issues/10)
- **P2** [#11 Connect aircraft snapshots to a live external ADS-B feed](https://github.com/IncredibleZuess/FerriFinch/issues/11)
- **P2** [#12 Compare dithering and changed tiles for image updates](https://github.com/IncredibleZuess/FerriFinch/issues/12)

## [v0.3.0](https://github.com/IncredibleZuess/FerriFinch/milestone/3)

Evaluate voice notes and slow-scan image workflows within measured airtime budgets.

- **P1** [#13 Prototype short Codec2 voice notes on the Cardputer](https://github.com/IncredibleZuess/FerriFinch/issues/13)
- **P2** [#14 Decode Robot36 SSTV locally and send a thumbnail](https://github.com/IncredibleZuess/FerriFinch/issues/14)

Use the linked issues for current status and acceptance criteria. Add test evidence to the issue and link the pull request that resolves it.
