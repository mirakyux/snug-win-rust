//! Windows service composition for the application controller.
//!
//! The controller owns orchestration and lifecycle; this module owns the concrete
//! Windows implementations it needs. Keeping that boundary here also leaves a
//! narrow seam for controller tests without changing the core service traits.

use std::sync::Arc;

use snug_core::desk::AppControl;
use snug_core::{AppConfig, Paths};
use snug_win::crossdesk::CrossDeskSensor;
use snug_win::{WinApps, WinPhoneDisplays, WinWindows};

use super::TouchEventQueue;

type UuSensorFactory = fn() -> snug_win::UuSensor;
type CrossDeskSensorFactory = fn() -> CrossDeskSensor;

fn default_uu_sensor() -> snug_win::UuSensor {
    snug_win::UuSensor::new()
}

fn default_crossdesk_sensor() -> CrossDeskSensor {
    CrossDeskSensor::new()
}

/// Concrete platform services used by [`super::Controller`].
pub(super) struct PlatformServices {
    pub(super) displays: Arc<WinPhoneDisplays>,
    pub(super) windows: Arc<WinWindows>,
    pub(super) apps: Arc<dyn AppControl>,
    pub(super) touch: Arc<snug_win::TouchHook>,
    pub(super) selection_actions: Arc<snug_win::WinSelectionActions>,
    pub(super) uu_sensor_factory: UuSensorFactory,
    pub(super) crossdesk_sensor_factory: CrossDeskSensorFactory,
}

impl PlatformServices {
    /// Build the normal Windows implementation used by the application binary.
    pub(super) fn from_windows(
        paths: &Paths,
        config: &AppConfig,
        touch_events: Arc<TouchEventQueue>,
    ) -> Self {
        let displays = Arc::new(WinPhoneDisplays::with_screen_source(
            paths,
            config.use_uu_super_screen,
        ));
        displays.set_phone_safe_area(config.phone_safe_area);
        Self {
            displays,
            windows: Arc::new(WinWindows::new()),
            apps: Arc::new(WinApps::new()),
            touch: Arc::new(snug_win::TouchHook::with_parts(
                Arc::new(snug_win::touch::WinInput),
                Arc::new(super::HookEvents {
                    queue: touch_events.clone(),
                }),
            )),
            selection_actions: Arc::new(snug_win::WinSelectionActions::new()),
            uu_sensor_factory: default_uu_sensor,
            crossdesk_sensor_factory: default_crossdesk_sensor,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{default_crossdesk_sensor, default_uu_sensor};

    #[test]
    fn default_sensor_factories_are_typed_and_callable() {
        let _uu = default_uu_sensor();
        let _crossdesk = default_crossdesk_sensor();
    }
}
