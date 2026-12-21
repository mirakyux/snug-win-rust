use super::{
    AppConfig, PhoneChoice, PhoneScreenSpec, ResolutionDraft, ScreenConfig, ScreenResolution,
    SettingsWindow, egui,
};
use snug_core::{DeviceKind, PhoneCatalog, PhoneModel, ScreenOrientation};
use snug_core::config::DisplayNameError;
use snug_core::i18n::{self, Language};
use snug_core::phone_models::Brand;
use std::borrow::Cow;
use crate::theme::tokens;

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
    let input = egui::TextEdit::singleline(draft).hint_text(trf!(
        "留空使用 {automatic}",
        "Default: {automatic}",
        "既定：{automatic}"
    ));
    let response = if desktop {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr!("显示器短名", "Display alias", "表示用の短縮名"));
            ui.add(input.desired_width(180.0))
        }).inner
    } else {
        ui.label(tr!("显示器短名", "Display alias", "表示用の短縮名"));
        ui.add_sized([ui.available_width(), 48.0], input)
    };
    let result = cfg.validate_display_name(screen, draft);
    if let Err(error) = result {
        let message = match error {
            DisplayNameError::InvalidCharactersOrLength => tr!(
                "请输入最多 13 个英文字母、数字、空格或半角标点。",
                "Use up to 13 ASCII letters, digits, spaces or punctuation marks.",
                "半角英数字、スペース、記号を13文字以内で入力してください。",
            ),
            DisplayNameError::InUse => tr!(
                "这个短名已被另一块屏幕使用。",
                "Another screen uses this alias.",
                "ほかの画面がこの短縮名を使用しています。",
            ),
        };
        ui.colored_label(ui.visuals().error_fg_color, message);
    } else if cfg.use_uu_super_screen {
        ui.weak(tr!("复用 UU 超级屏时，沿用该屏原名。", "UU Super Screen keeps its existing name.", "UU スーパー画面では元の名前を使います。"));
    } else if screen.is_some() {
        ui.weak(tr!(
            "下次创建虚拟屏时，将此名称上报给 Windows。",
            "Windows will see this name the next time the screen is created.",
            "次回の画面作成時に、この名前を Windows に通知します。",
        ));
    } else {
        ui.weak(tr!(
            "创建虚拟屏时，将此名称上报给 Windows。",
            "Windows will see this name when the screen is created.",
            "画面の作成時に、この名前を Windows に通知します。",
        ));
    }
    (response, result)
}

// Keep the bundled catalog's IDs for lookups and saved choices. Only translate its labels.
fn brand_label(brand: &Brand) -> &str {
    if brand.name == "通用" {
        return tr!("通用", "Generic", "汎用");
    }
    if !brand.name.is_ascii() && matches!(i18n::current(), Language::English | Language::Japanese)
        && let Some(alias) = brand.aliases.iter().find(|alias| alias.is_ascii())
    {
        return alias;
    }
    &brand.name
}

fn model_label(model: &PhoneModel) -> Cow<'_, str> {
    let name = model.name.as_str();
    let language = i18n::current();
    if name.is_ascii() || !matches!(language, Language::English | Language::Japanese) {
        return name.into();
    }
    let name = name.split(' ')
        .map(|part| match part {
            "内屏" => tr!("内屏", "Inner", "メイン画面"),
            "外屏" => tr!("外屏", "Cover", "カバー画面"),
            "天玑版" => "Dimensity",
            "青春版" => "Lite",
            "焕新版" => "Refresh",
            "至尊版" => "Ultra",
            "探索版" => "Explorer",
            "极速版" => "Speed",
            "电竞版" => "Gaming",
            "游戏增强版" => "Gaming Enhanced",
            "元气版" => "Energy",
            "超能版" => "Power",
            "至臻版" => "Ultimate",
            "直屏版" => "Flat Display",
            "竞速版" => "Racing",
            "活力版" => "Vitality",
            "大师探索版" => "Master Explorer",
            "大师版" => "Master",
            "闪速版" => "Flash",
            "无界版" => "Unbounded",
            "拯救者电竞手机" => "Legion Phone",
            "拯救者" => "Legion",
            "小新" => "Xiaoxin",
            _ => part,
        })
        .collect::<Vec<_>>()
        .join(" ");
    if language == Language::Japanese {
        name.replace(" 英寸", "インチ").replace("第 ", "第").replace(" 代", "世代").into()
    } else {
        name.replace(" 英寸", "-inch").replace("第 ", "Gen ").replace(" 代", "")
            .replace('（', " (").replace('）', ")").into()
    }
}

fn model_picker(
    ui: &mut egui::Ui,
    kind: DeviceKind,
    selected: Option<&str>,
) -> Option<Option<PhoneChoice>> {
    let catalog = PhoneCatalog::bundled();
    let mut picked = None;
    let brands = catalog.brands_in(&[kind]);
    let current = selected.and_then(|id| catalog.find_model_of_kind(id, kind));
    let display_brand = |name: &str| {
        brands.iter().find(|entry| entry.name == name).map(|entry| brand_label(entry))
    };
    let selected_label = current.map(|model| {
        let brand = display_brand(&model.brand).unwrap_or(&model.brand);
        format!("{} {}", brand, model_label(model))
    });
    let name = selected_label.as_deref().or(selected).unwrap_or(tr!("自定义", "Custom", "カスタム"));
    let label = trf!("机型 · {name}", "Model · {name}", "機種 · {name}");
    egui::CollapsingHeader::new(label)
        .id_salt(("device-model", kind))
        .wrap_mode(egui::TextWrapMode::Wrap)
        .show(ui, |ui| {
            ui.spacing_mut().interact_size.y = ui.spacing().interact_size.y.max(44.0);
            let key = ui.make_persistent_id(("model-brand", kind));
            let mut brand = ui
                .data(|data| data.get_temp::<String>(key))
                .or_else(|| current.map(|m| m.brand.clone()))
                .or_else(|| brands.first().map(|b| b.name.clone()))
                .unwrap_or_default();
            ui.label(tr!("品牌", "Brand", "メーカー"));
            egui::ComboBox::from_id_salt("brand")
                .selected_text(display_brand(&brand).unwrap_or(&brand))
                .width(ui.available_width().min(320.0))
                .truncate()
                .show_ui(ui, |ui| {
                    for entry in &brands {
                        if ui
                            .selectable_label(brand == entry.name, brand_label(entry))
                            .clicked()
                        {
                            brand.clone_from(&entry.name);
                        }
                    }
                });
            ui.data_mut(|data| data.insert_temp(key, brand.clone()));
            ui.label(tr!("型号", "Model", "モデル"));
            let current_name = current
                .filter(|model| model.brand == brand)
                .map(model_label);
            egui::ComboBox::from_id_salt("model")
                .selected_text(current_name.as_deref().unwrap_or(tr!("选择型号", "Choose model", "モデルを選択")))
                .width(ui.available_width().min(320.0))
                .truncate()
                .show_ui(ui, |ui| {
                    if let Some(entry) = brands.iter().find(|entry| entry.name == brand) {
                        for model in &entry.models {
                            if ui
                                .selectable_label(Some(model) == current, model_label(model).as_ref())
                                .clicked()
                            {
                                picked = Some(Some(PhoneChoice::from_model(model)));
                            }
                        }
                    }
                });
            if selected.is_some() && ui.button(tr!("改用自定义尺寸", "Use custom dimensions", "カスタムサイズを使う")).clicked() {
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
    pub(super) fn sync_new_screen_kind(&mut self, previous: DeviceKind) {
        if previous == self.new_screen_kind {
            return;
        }
        self.new_screen_model = None;
        if !self.new_screen_resolution.custom
            && self.new_screen_resolution.resolution()
                == Some(ScreenResolution::default_for(previous.usual_orientation()))
        {
            self.new_screen_resolution.fill_size(ScreenResolution::default_for(
                self.new_screen_kind.usual_orientation(),
            ));
        }
    }

    pub(super) fn new_model_controls(&mut self, ui: &mut egui::Ui, target_height: f32) {
        let selected = self
            .new_screen_model
            .as_ref()
            .and_then(|choice| choice.model.as_deref());
        if let Some(choice) = model_picker(ui, self.new_screen_kind, selected) {
            self.new_screen_model = choice;
        }
        if let Some(device) = &self.new_screen_model {
            self.new_screen_resolution.model_suggestion(
                ui, device, self.new_screen_kind.usual_orientation(), target_height,
            );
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

    pub(super) fn reset_name_draft(&mut self, screen: &ScreenConfig) {
        // The built-in name is a localized hint, never a value to save after switching languages.
        if screen.name == snug_core::PHONE_SCREEN_NAME {
            self.screen_name_draft.clear();
        } else {
            self.screen_name_draft.clone_from(&screen.name);
        }
    }

    pub(super) fn edit_screen_name(
        &mut self,
        ui: &mut egui::Ui,
        screen: &mut ScreenConfig,
        desktop: bool,
    ) -> bool {
        let input = egui::TextEdit::singleline(&mut self.screen_name_draft)
            .hint_text(super::screen_name(&screen.name));
        let (response, save) = if desktop {
            ui.label(tr!("名称", "Name", "名前"));
            (ui.add(input.desired_width(180.0)), egui::Button::new(tr!("保存名称", "Save name", "名前を保存")))
        } else {
            ui.label(tr!("名字", "Name", "名前"));
            (
                ui.add_sized([ui.available_width(), tokens::FIELD_HEIGHT], input),
                egui::Button::new(tr!("保存名字", "Save name", "名前を保存")).min_size(egui::vec2(112.0, tokens::TOUCH_TARGET)),
            )
        };
        let name = self.screen_name_draft.trim();
        let can_save = !name.is_empty() && name != screen.name;
        let clicked = ui.add_enabled(can_save, save).clicked();
        let enter = response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        if can_save && (clicked || enter) {
            screen.name = name.to_owned();
            return true;
        }
        false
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
        let mut save = egui::Button::new(tr!("保存短名", "Save alias", "短縮名を保存"));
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

    pub(super) fn confirm_add_screen(
        &mut self,
        ui: &mut egui::Ui,
        cfg: &mut AppConfig,
        display_name: Result<Option<String>, DisplayNameError>,
        button: egui::Button<'_>,
    ) {
        let draft = self.new_screen_resolution.resolution().zip(display_name.ok());
        let screen_count = cfg.effective_screens().len();
        let can_add = draft.is_some() && screen_count < ScreenConfig::LIMIT;
        if !ui.add_enabled(can_add, button).clicked() {
            return;
        }
        let Some((size, display_name)) = draft else { return };
        let orientation = size.orientation();
        let device = self
            .new_screen_model
            .take()
            .unwrap_or_else(|| manual_device(self.new_screen_kind, size));
        let name = match (self.new_screen_name.trim(), device.model.is_some()) {
            ("", true) => ScreenConfig::suggested_name(&device, orientation),
            ("", false) => trf!("屏幕 {}", "Screen {}", "画面 {}", screen_count + 1),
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

    pub(super) fn remove_screen(&mut self, cfg: &mut AppConfig, id: &str) {
        *cfg = cfg.with_screen_removed(id);
        self.resolution_drafts.remove(id);
        self.screen_detail = None;
        self.confirm_delete = false;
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
        screen.device = device;
        if automatic_name {
            screen.name = ScreenConfig::suggested_name(&screen.device, screen.orientation);
            self.reset_name_draft(screen);
        }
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
        let label = trf!("添加同设备{}", "Add {} for this device", "同じデバイスの{}を追加", direction.display_name());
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_localizes_the_choices_without_renaming_model_ids() {
        let catalog = PhoneCatalog::bundled();
        let id = "Apple iPhone Duo 内屏";
        let model = catalog.find_model_of_kind(id, DeviceKind::Phone).unwrap();
        i18n::with_language(Language::English, || {
            for brand in &catalog.brands {
                assert!(brand_label(brand).is_ascii(), "{}", brand.name);
                for model in &brand.models {
                    let label = model_label(model);
                    assert!(!label.chars().any(|c| ('一'..='鿿').contains(&c)), "{label}");
                }
            }
            assert_eq!(model_label(model), "iPhone Duo Inner");
        });
        i18n::with_language(Language::Japanese, || {
            assert_eq!(model_label(model), "iPhone Duo メイン画面");
            assert_eq!(PhoneChoice::from_model(model).model.as_deref(), Some(id));
        });
    }
}
