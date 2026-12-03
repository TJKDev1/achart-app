# AChart

A desktop charting and trading app for traders, built on
[AChartEngine](https://github.com/TJKDev1/achartengine). Most of the app is plugins, written
against the same public plugin API anyone can use.

> **Status:** design. Nothing is built yet. [docs/VISION.md](docs/VISION.md) describes what the
> app will be.

- Scripts are written in [ChartScript](https://github.com/TJKDev1/chartscript).
- [docs/NEUTRALITY.md](docs/NEUTRALITY.md) lists what exchange broker programs may never change
  in the app.
- Which code lives here and which in the engine: the engine's
  [ADR 0023](https://github.com/TJKDev1/achartengine/blob/main/docs/adr/0023-open-app-and-desktop-host.md).

## Working on the app and the engine together

Check both out side by side:

```
achart/
  achartengine/
  achart-app/
```

Once this repo has a Cargo workspace, it depends on the engine by git revision. To use your local
engine checkout instead, add this uncommitted `.cargo/config.toml` here (it's in `.gitignore`):

```toml
[patch."https://github.com/TJKDev1/achartengine"]
achart-core = { path = "../achartengine/crates/achart-core" }
achart-host = { path = "../achartengine/crates/achart-host" }
```

## License

[GPL-3.0](LICENSE), with an [additional permission](PLUGIN-EXCEPTION.md) that lets plugins of
any licence run in the app. The engine and ChartScript are MIT OR Apache-2.0.
