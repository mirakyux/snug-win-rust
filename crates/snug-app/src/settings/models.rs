use super::{
    AppConfig, PhoneChoice, PhoneScreenSpec, ResolutionDraft, ScreenConfig, ScreenResolution,
    SettingsWindow, egui,
};
use snug_core::{DeviceKind, PhoneCatalog, ScreenOrientation};
use snug_core::config::DisplayNameError;

fn display_name_field(
    ui: &mut egui::Ui,
    cfg: &AppConfig,
    screen: Option<&ScreenConfig>,
    draft: &mut String,
    desktop: bool,
) -> (egui::Response, Result<Option<String>, DisplayNameError>) {
    let automatic = screen.map_or_else(
        || cfg.next_automatic_display_name(),
        ScreenConfig::automatic_display_name,
    );
    let input = egui::TextEdit::singleline(draft).hint_text(format!("留空使用 {automatic}"));
    let response = if desktop {
        ui.horizontal_wrapped(|ui| {
            ui.label("显示器短名");
            ui.add(input.desired_width(180.0))
        }).inner
    } else {
        ui.label("显示器短名");
        ui.add_sized([ui.available_width(), 48.0], input)
    };
    let result = cfg.validate_display_name(screen, draft);
    if let Err(error) = result {
        let message = match error {
            DisplayNameError::InvalidCharactersOrLength => "请输入最多 13 个英文字母、数字、空格或半角标点。",
            DisplayNameError::InUse => "这个短名已被另一块屏幕使用。",
        };
        ui.colored_label(ui.visuals().error_fg_color, message);
    } else if cfg.use_uu_super_screen {
        ui.weak("复用 UU 超级屏时，沿用该屏原名。");
    } else if screen.is_some() {
        ui.weak("下次创建虚拟屏时，将此名称上报给 Windows。");
    } else {
        ui.weak("创建虚拟屏时，将此名称上报给 Windows。");
    }
    (response, result)
}

fn model_picker(
    ui: &mut egui::Ui,
    kind: DeviceKind,
    selected: Option<&str>,
) -> Option<Option<PhoneChoice>> {
    let catalog = PhoneCatalog::bundled();
    let mut picked = None;
    let label = format!("机型 · {}", selected.unwrap_or("自定义"));
    egui::CollapsingHeader::new(label)
        .id_salt(("device-model", kind))
        .show(ui, |ui| {
            ui.spacing_mut().interact_size.y = ui.spacing().interact_size.y.max(44.0);
            let current = selected.and_then(|name| catalog.find_model_of_kind(name, kind));
            let brands = catalog.brands_in(&[kind]);
            let key = ui.make_persistent_id(("model-brand", kind));
            let mut brand = ui
                .data(|data| data.get_temp::<String>(key))
                .or_else(|| current.map(|m| m.brand.clone()))
                .or_else(|| brands.first().map(|b| b.name.clone()))
                .unwrap_or_default();
            ui.label("品牌");
            egui::ComboBox::from_id_salt("brand")
                .selected_text(&brand)
                .width(ui.available_width().min(320.0))
                .truncate()
                .show_ui(ui, |ui| {
                    for entry in &brands {
                        if ui
                            .selectable_label(brand == entry.name, &entry.name)
                            .clicked()
                        {
                            brand.clone_from(&entry.name);
                        }
                    }
                });
            ui.data_mut(|data| data.insert_temp(key, brand.clone()));
            ui.label("型号");
            let current_name = current
                .filter(|model| model.brand == brand)
                .map_or("选择型号", |model| &model.name);
            egui::ComboBox::from_id_salt("model")
                .selected_text(current_name)
                .width(ui.available_width().min(320.0))
                .truncate()
                .show_ui(ui, |ui| {
                    if let Some(entry) = brands.iter().find(|entry| entry.name == brand) {
                        for model in &entry.models {
                            if ui
                                .selectable_label(Some(model) == current, &model.name)
                                .clicked()
                            {
                                picked = Some(Some(PhoneChoice::from_model(model)));
                            }
                        }
                    }
                });
            if selected.is_some() && ui.button("改用自定义尺寸").clicked() {
                picked = Some(None);
            }
        });
    picked
}

fn manual_device(kind: DeviceKind, size: ScreenResolution) -> PhoneChoice {
    PhoneChoice {
        model: None,
        kind,
        screen: PhoneScreenSpec::new(
            size.width.min(size.height),
            size.width.max(size.height),
            None,
        ),
    }
}

impl SettingsWindow {
    pub(super) fn new_model_controls(&mut self, ui: &mut egui::Ui) {
        let selected = self
            .new_screen_model
            .as_ref()
            .and_then(|choice| choice.model.as_deref());
        if let Some(choice) = model_picker(ui, self.new_screen_kind, selected) {
            if let Some(device) = &choice {
                let direction = self.new_screen_resolution.resolution().map_or(
                    device.kind.usual_orientation(),
                    ScreenResolution::orientation,
                );
                let direction = if device.kind.is_touch() {
                    direction
                } else {
                    ScreenOrientation::Landscape
                };
                self.new_screen_resolution = ResolutionDraft::from_resolution(
                    ScreenResolution::for_device(device, direction),
                );
            }
            self.new_screen_model = choice;
        }
    }

    pub(super) fn new_display_name_field(
        &mut self,
        ui: &mut egui::Ui,
        cfg: &AppConfig,
        desktop: bool,
    ) -> Result<Option<String>, DisplayNameError> {
        display_name_field(ui, cfg, None, &mut self.new_screen_display_name, desktop).1
    }

    pub(super) fn edit_display_name(
        &mut self,
        ui: &mut egui::Ui,
        cfg: &AppConfig,
        screen: &mut ScreenConfig,
        desktop: bool,
    ) -> bool {
        let (input, name) = display_name_field(
            ui, cfg, Some(screen), &mut self.screen_display_name_draft, desktop,
        );
        let can_save = name.as_ref().is_ok_and(|name| *name != screen.display_name);
        let mut save = egui::Button::new("保存短名");
        if !desktop {
            save = save.min_size(egui::vec2(112.0, 48.0));
        }
        let clicked = ui.add_enabled(can_save, save).clicked();
        let enter = input.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        if can_save && (clicked || enter) && let Ok(name) = name {
            self.screen_display_name_draft = name.clone().unwrap_or_default();
            screen.display_name = name;
            return true;
        }
        false
    }

    pub(super) fn add_screen_from_draft(
        &mut self,
        cfg: &mut AppConfig,
        size: ScreenResolution,
        display_name: Option<String>,
    ) {
        let screen_count = cfg.effective_screens().len();
        if screen_count >= ScreenConfig::LIMIT {
            return;
        }
        let orientation = size.orientation();
        let device = self
            .new_screen_model
            .take()
            .unwrap_or_else(|| manual_device(self.new_screen_kind, size));
        let name = match (self.new_screen_name.trim(), device.model.is_some()) {
            ("", true) => ScreenConfig::suggested_name(&device, orientation),
            ("", false) => format!("屏幕 {}", screen_count + 1),
            (name, _) => name.into(),
        };
        *cfg = cfg.with_new_screen(ScreenConfig {
            id: String::new(),
            orientation,
            device,
            enabled: true,
            name,
            display_name,
            display_number: 0,
            resolution: Some(size),
            alternate_resolution: None,
            behavior: None,
            fit_remote: None,
        });
        self.new_screen_name.clear();
        self.new_screen_display_name.clear();
        self.new_screen_resolution = ResolutionDraft::from_resolution(
            ScreenResolution::default_for(self.new_screen_kind.usual_orientation()),
        );
        self.adding_screen = false;
    }

    pub(super) fn edit_model(&mut self, ui: &mut egui::Ui, screen: &mut ScreenConfig) -> bool {
        let response = ui.push_id(("edit-model", &screen.id), |ui| {
            model_picker(ui, screen.device.kind, screen.device.model.as_deref())
        });
        let Some(selected) = response.inner else {
            return false;
        };
        let size = screen.applied_resolution();
        let automatic_name =
            screen.name == ScreenConfig::suggested_name(&screen.device, screen.orientation);
        let device = selected.unwrap_or_else(|| manual_device(screen.device.kind, size));
        if screen.device == device {
            return false;
        }
        if device.model.is_some() {
            screen.resolution = Some(ScreenResolution::for_device(&device, screen.orientation));
            screen.alternate_resolution = None;
        }
        screen.device = device;
        if automatic_name {
            screen.name = ScreenConfig::suggested_name(&screen.device, screen.orientation);
            self.screen_name_draft.clone_from(&screen.name);
        }
        self.resolution_drafts.remove(&screen.id);
        true
    }

    pub(super) fn add_other_direction(
        ui: &mut egui::Ui,
        cfg: &mut AppConfig,
        screen: &ScreenConfig,
    ) {
        if !screen.device.kind.is_touch() {
            return;
        }
        let direction = match screen.orientation {
            ScreenOrientation::Portrait => ScreenOrientation::Landscape,
            ScreenOrientation::Landscape => ScreenOrientation::Portrait,
        };
        let label = format!("添加同设备{}", direction.display_name());
        let screens = cfg.effective_screens();
        let available = screens.len() < ScreenConfig::LIMIT
            && !screens
                .iter()
                .any(|other| other.device == screen.device && other.orientation == direction);
        if ui
            .add_enabled(
                available,
                egui::Button::new(label).min_size(egui::vec2(0.0, 44.0)),
            )
            .clicked()
        {
            let mut copy = screen.clone();
            copy.id = snug_core::config::new_guid();
            copy.orientation = direction;
            copy.enabled = true;
            copy.display_name = None;
            copy.name = format!(
                "{} {}",
                screen.device.model.as_deref().unwrap_or(&screen.name),
                direction.display_name()
            );
            let model_default = ScreenResolution::for_device(&screen.device, screen.orientation);
            copy.resolution = if screen.device.model.is_some()
                && screen.resolution == Some(model_default)
                && screen.alternate_resolution.is_none()
            {
                Some(ScreenResolution::for_device(&screen.device, direction))
            } else {
                Some(screen.resolution_for(direction))
            };
            copy.alternate_resolution = screen.resolution;
            *cfg = cfg.with_new_screen(copy);
        }
    }
}
