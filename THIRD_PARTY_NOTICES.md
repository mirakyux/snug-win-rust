# Third-Party Notices

SnugWin incorporates or relies on the following third-party projects and data:

1. **zephyr4123/snug**
   - URL: https://github.com/zephyr4123/snug
   - License: MIT License
   - Copyright (c) 2026 AoyamaShou, zephyr4123
   - Usage: Product design, core state machine architecture (`PhoneDesk`, `ScreenFit`, `TouchTranslator`, `Screenshots`, `CropGeometry`, `RemoteSession`), brand dual-screen app icon (`Assets/AppIcon`), and phone model dataset (`Assets/phone-models.json`).

2. **MolotovCherry/virtual-display-rs**
   - The bundled Windows IddCx driver is built from the [Snug-maintained source](vendor/virtual-display-rs), derived from upstream commit [22fcd2e](https://github.com/MolotovCherry/virtual-display-rs/tree/22fcd2e065aac13745cb27dc869848091b9e3a23). The driver ZIP includes the [MIT license](vendor/virtual-display-rs/LICENSE) and the [driver logger license](vendor/virtual-display-rs/driver-logger/LICENSE).

3. **.NET Runtime / WPF / xUnit**
   - License: MIT License / Apache-2.0
   - Copyright (c) .NET Foundation and Contributors.

4. **Phosphor Icons / egui-phosphor**
   - URL: https://phosphoricons.com/ · https://github.com/rometools/egui-phosphor
   - License: MIT License; bundled copies are in `crates/snug-app/assets/fonts/licenses/Phosphor-Icons-MIT.txt` and `egui-phosphor-MIT.txt`.
   - Copyright (c) 2020-2021 Phosphor Icons; (c) 2023 Romet Tagobert.
   - Usage: Licensed regular icon font and glyphs used by the Snug interface.
