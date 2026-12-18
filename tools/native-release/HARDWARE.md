# Test installation and recovery on Cardputer-Adv

**Hardware verification is pending.** Use a spare, backed-up test board.
Record the actual tags, results and redacted partition lists for issues
#1 and #7. The host parser test cannot establish persistence or boot behavior.

| Board | Cap | Launcher | Native app | Physical result |
| --- | --- | --- | --- | --- |
| Cardputer-Adv, ESP32-S3, 8 MiB | Cap LoRa-1262 | 3.1.0, SD | Record both tested tags | Untested |

## Back up before testing

1. Use stable power. Confirm the board, flash size and Launcher version.
   Check that **Enter** during the Launcher splash opens its menu.
   Stop if you cannot reliably return to Launcher.
2. Copy the SD card privately. Save an unrelated app's test setting.
   Record the free ranges and partition list in **PMan**. Keep offsets,
   sizes, types and public labels. Redact personal labels, identifiers,
   credentials, coordinates, channel links and paths.
3. Use an unencrypted test board without secure boot or read restrictions.
   For a protected board, stop and use its established recovery process.
   In a private directory outside the repository, set `PORT` to the
   confirmed board's serial port. With esptool 5, save the full flash and
   verify the copy before installation. Keep the board in download mode
   between reads so the running app cannot change flash.

```sh
umask 077
esptool --chip esp32s3 --port "$PORT" --after no-reset read-flash 0 0x800000 before.bin
esptool --chip esp32s3 --port "$PORT" verify-flash 0 before.bin
sha256sum before.bin > before.sha256
```

Keep the backup encrypted and private. Never attach flash dumps, SD
backups or raw serial logs to an issue.

## Install and update

1. [Verify both releases](README.md). For a fresh install, require one
   contiguous free range starting on a 64 KiB boundary that fits the
   verifier's reported total. Check that `ffprefs` is unused. Launcher can
   [reclaim data automatically or reuse a matching label](https://github.com/bmorcelli/Launcher/blob/3.1.0/src/partition_install_layout.cpp).
   If space is tight or the label belongs to another build, stop before
   **Install**. Use a different backed-up board. Never accept a prompt to
   remove unrelated data.
2. Use a clean test card without previous Launcher backups. Launcher
   can restore saved partitions separately from the package. Avoid
   updating a hybrid installation. Copy only the first verified SD package
   to the card. Follow this path.

```text
Launcher → SD → FerriFinch-<first tag>-Cardputer-Adv-M5Launcher-3.1.bin → Install
```

3. Check the first version on boot. Save a nondefault setting that uses
   `ffprefs`. Restart and press **Enter** during the Launcher splash.
   Verify that **PMan** shows one data partition named `ffprefs` with
   subtype `0x82` and size `0x70000`. Record its offset. Boot the
   unrelated app and check its setting. Boot FerriFinch and check its setting.
4. Return to Launcher. Copy the second verified package to SD. Confirm
   the new app fits the original slot for the first update test.

```text
Launcher → SD → FerriFinch-<second tag>-Cardputer-Adv-M5Launcher-3.1.bin → Update FerriFinch…
```

5. Stop if Launcher offers only **Install** or targets a different app.
   Confirm the new version boots. Repeat the settings and return checks.
   Compare the partition lists before installation, after installation
   and after update. Record free ranges, changes and test outcomes.
   Include redacted photos of the menus only after the physical run.

## Recover after a failure

1. Wait for any active write to finish. Restart and press **Enter**
   during the [Launcher splash](https://github.com/bmorcelli/Launcher/blob/3.1.0/src/main.cpp).
   Select the known-good unrelated app. If data is intact and Launcher
   offers the correct update target, retry with the previous verified SD
   package only when the settings format supports rollback.
2. If Launcher will not start or partitions changed unexpectedly, stop
   installing. A full restore overwrites all changes since the backup.
   Confirm the same board and its original private backup. Enter the
   board's ROM download mode. Never use a release package in these commands.

```sh
sha256sum -c before.sha256 &&
esptool --chip esp32s3 --port "$PORT" --after no-reset write-flash 0 before.bin &&
esptool --chip esp32s3 --port "$PORT" verify-flash 0 before.bin
```

3. On verification failure, stop. Keep the backup and do not force writes.
   On success, restore the matching SD contents. Restart normally and
   confirm Launcher, the original partition list and the unrelated app's
   setting. Record recovery results separately from install results.
