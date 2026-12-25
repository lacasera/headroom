# Headroom

A small menu bar app for the Mac. When space runs low, it pops up with what you can delete.

<img src="docs/popup.png" width="400" alt="The popup: 12 GB left, and a list of things that are safe to delete">

- **Warns once** when free space drops below your limit (30 GB unless you change it), then again only if 5 GB more goes or a day passes.
- **Safe to delete:** things your tools make or download again, such as `node_modules`, Rust builds, Xcode build files and download caches. Projects nobody touched for 14 days are ticked; anything used lately is not.
- **Look first:** simulators, Docker, Downloads and other things that can hold your work. Headroom shows where they are and never deletes them.

Deleting is for good, and always asks first.

## What it may delete

Only what `src/rules.rs` lists. A folder in a project must also sit beside the file that makes it (`node_modules` beside `package.json`) and be ignored by git with nothing in it tracked. This is checked again right before deleting. Links are never followed. `tests/safety.rs` covers these rules.

## Install

There is no download yet; build it on your Mac. You need macOS 13 or later, Xcode's command line tools and [rustup](https://rustup.rs).

```sh
scripts/bundle.sh
cp -R dist/Headroom.app /Applications/
open /Applications/Headroom.app
```

To keep macOS permissions between builds, sign with your own certificate: `HEADROOM_SIGN="Apple Development: ..." scripts/bundle.sh`.

## Use

```sh
scripts/bundle.sh              # builds and signs dist/Headroom.app
target/release/headroom report # the same list in a terminal; deletes nothing
cargo test
scripts/pictures.sh <folder>   # draws the popup on made-up finds
```

Settings and the last scan are in `~/Library/Application Support/Headroom`. Nothing leaves the Mac.

Built with Rust and [rune](https://github.com/anomalyco/rune).

## Licence

[MIT](LICENSE)
