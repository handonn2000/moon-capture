# tinyASR

The source of [tinyASR](https://github.com/dkaraush/tinyasr) by Telegram, Apache-2.0, at commit
`caecfc07cc1ebc5cc13337642ae7641c56455a6d`. Only `src`, `LICENSE` and `Cargo.toml` are here.
`Cargo.toml` has lost the lines `include` and `readme`, which are only for publishing, and allows
all warnings.
Nothing else was changed, and nothing should be: this is not our code, so our lints and
formatting do not apply.

It is a copy because the version on crates.io is old and under the GPL, and the repository of
tinyASR has more than a gigabyte of models, which every build would have to download.

To update it, replace `src` and `LICENSE`, change the commit above, run `cargo test` and measure
the accuracy again ([ADR 6](../../docs/adr/0006-tinyasr-as-the-light-model.md)). A model needs a
library whose `version()` is at least the `version` in tinyASR's `models.json`.
