# Contributing to FerriFinch

Start with a GitHub issue. Include the board, cap, launcher version and reproduction steps for hardware reports. Omit coordinates, keys, channel URLs and device identifiers.

Apply the relevant `area:` labels, one priority and a work type. Add `hardware needed` for device checks. Use P0 for first-release blockers, P1 for milestone commitments and P2 for exploratory work. Select a milestone from the [roadmap](ROADMAP.md).

## Feature workflow

1. Branch from an up-to-date `main` using `feat/<issue>-<topic>` or `fix/<issue>-<topic>`.
2. Use Conventional Commits such as `feat(images): retry a missing preview packet`.
3. Follow the [local checks](prototype/README.md). Include build results for firmware changes and separate hardware evidence from host simulation.
4. Open a pull request against `main` and link the issue with `Closes #123`. Apply matching labels. Keep each pull request focused on one change.

## Release workflow

Tag the reviewed commit with a prefixed semantic version such as `v0.1.0-alpha.1`. Mark prereleases on GitHub. Include the version, board and installation method in firmware filenames. Publish SHA256SUMS and corresponding source. Verify the public download against the local build. Keep factory images separate from M5Launcher packages.
