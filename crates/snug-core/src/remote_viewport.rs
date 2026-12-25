//! Remote client chrome, ported from snug v2.16.5 / snug-win v1.9.
//! These profiles only propose pixels in the editor. Saved explicit modes remain authoritative.
use crate::config::ScreenResolution;
use crate::{DeviceKind, ScreenConfig, ScreenOrientation};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FitRemote {
    Uu,
    CrossDesk,
    RustDesk,
    AskLink,
    ToDesk,
    FullScreen,
}

impl FitRemote {
    pub const ALL: [Self; 6] = [
        Self::Uu,
        Self::CrossDesk,
        Self::RustDesk,
        Self::AskLink,
        Self::ToDesk,
        Self::FullScreen,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Uu => tr!("UU远程", "UU Remote", "UU Remote"),
            Self::AskLink => tr!("连连控", "AskLink", "AskLink"),
            Self::FullScreen => tr!("铺满整屏", "Full screen", "画面全体に合わせる"),
            _ => self.config_value(),
        }
    }

    pub(crate) fn config_value(self) -> &'static str {
        match self {
            Self::Uu => "UU远程",
            Self::CrossDesk => "CrossDesk",
            Self::RustDesk => "RustDesk",
            Self::AskLink => "连连控",
            Self::ToDesk => "ToDesk",
            Self::FullScreen => "full-screen",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|r| r.config_value().eq_ignore_ascii_case(text.trim()))
            .or_else(|| text.trim().eq_ignore_ascii_case("uu").then_some(Self::Uu))
            .or_else(|| {
                text.trim()
                    .eq_ignore_ascii_case("asklink")
                    .then_some(Self::AskLink)
            })
    }

    /// Insets are device points, not Windows DPI or physical pixels.
    fn insets(self, kind: DeviceKind, direction: ScreenOrientation) -> (f64, f64) {
        use DeviceKind::*;
        use ScreenOrientation::*;
        match (self, kind, direction) {
            (Self::Uu, Phone, Portrait) => (0., 182.),
            (Self::Uu, Phone, Landscape) => (154., 0.),
            (Self::CrossDesk | Self::RustDesk, Phone, Landscape) => (124., 0.),
            (Self::ToDesk, Phone, Landscape) => (62., 0.),
            (Self::CrossDesk, Tablet, _) => (0., 44.),
            _ => (0., 0.),
        }
    }

    /// Keep the editor's short edge (clarity) while proposing the remote's usable aspect.
    /// Native-aspect panels and computer screens ignore client chrome, as upstream does.
    pub fn propose(
        self,
        screen: &ScreenConfig,
        current: ScreenResolution,
    ) -> Option<ScreenResolution> {
        if !current.is_valid() || !screen.device.screen.is_valid() {
            return None;
        }
        if !screen.device.kind.is_touch() {
            return Some(current);
        }
        let spec = screen.device.screen;
        let points = f64::from(spec.points.unwrap_or(
            if screen.device.kind == DeviceKind::Tablet {
                800
            } else {
                400
            },
        ));
        let (horizontal, mut vertical) = if spec.uses_native_aspect_ratio {
            (0., 0.)
        } else {
            self.insets(screen.device.kind, current.orientation())
        };
        let long_points = f64::from(spec.height) * points / f64::from(spec.width);
        // Only the part beyond 2:1 can contain a portrait phone's sensor cutout.
        // Keep short phones, tablets, native-aspect panels and full-screen mode intact.
        if !spec.uses_native_aspect_ratio
            && screen.device.kind == DeviceKind::Phone
            && current.orientation() == ScreenOrientation::Portrait
            && matches!(
                self,
                Self::CrossDesk | Self::RustDesk | Self::AskLink | Self::ToDesk
            )
        {
            vertical += 62_f64.min((long_points - 2. * points).max(0.));
        }
        let (width, height) = if current.orientation() == ScreenOrientation::Portrait {
            (points - horizontal, long_points - vertical)
        } else {
            (long_points - horizontal, points - vertical)
        };
        if width <= 0. || height <= 0. {
            return None;
        }
        let ratio = if current.orientation() == ScreenOrientation::Portrait {
            (height / width).clamp(1., 3.)
        } else {
            (height / width).clamp(0.3, 1.)
        };
        let short = f64::from(current.width.min(current.height));
        let proposed = if current.orientation() == ScreenOrientation::Portrait {
            ScreenResolution {
                width: short as i32,
                height: (short * ratio / 2.).round() as i32 * 2,
            }
        } else {
            ScreenResolution {
                width: (short / ratio / 2.).round() as i32 * 2,
                height: short as i32,
            }
        };
        proposed.is_valid().then_some(proposed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_match_upstream_insets_and_keep_explicit_clarity() {
        let screen = ScreenConfig::default();
        let current = ScreenResolution::DEFAULT;
        assert_eq!(
            FitRemote::Uu.propose(&screen, current),
            Some(ScreenResolution {
                width: 1080,
                height: 1900
            })
        );
        assert_eq!(
            FitRemote::CrossDesk.propose(&screen, current),
            Some(ScreenResolution {
                width: 1080,
                height: 2194
            })
        );
        assert_eq!(
            FitRemote::AskLink.propose(&screen, current),
            FitRemote::RustDesk.propose(&screen, current)
        );
        let horizontal = current.rotated();
        let uu = FitRemote::Uu.propose(&screen, horizontal).unwrap();
        let cross = FitRemote::CrossDesk.propose(&screen, horizontal).unwrap();
        let full = FitRemote::AskLink.propose(&screen, horizontal).unwrap();
        assert!(uu.width < cross.width && cross.width < full.width);
        assert_eq!(cross.height, horizontal.height);
        assert_eq!(
            screen.applied_resolution(),
            current,
            "proposal never writes config"
        );
    }

    #[test]
    fn full_screen_keeps_native_portrait_and_landscape_ratios() {
        let screen = ScreenConfig::default();
        let before = screen.clone();
        for native in [
            ScreenResolution {
                width: 1320,
                height: 2868,
            },
            ScreenResolution {
                width: 2868,
                height: 1320,
            },
        ] {
            assert_eq!(FitRemote::FullScreen.propose(&screen, native), Some(native));
        }
        assert_eq!(
            screen, before,
            "proposals must not apply dimensions or profiles"
        );
        assert_eq!(FitRemote::ALL.last(), Some(&FitRemote::FullScreen));
    }

    #[test]
    fn portrait_cutout_only_uses_the_excess_beyond_two_to_one() {
        for (width, height, points, expected_height) in [
            (750, 1334, 375, 1334),
            (1000, 2000, 500, 2000),
            (1000, 2100, 500, 2000),
            (1000, 2300, 500, 2176),
        ] {
            let mut screen = ScreenConfig::default();
            screen.device.screen = crate::PhoneScreenSpec::new(width, height, Some(points));
            let current = ScreenResolution { width, height };
            for remote in [
                FitRemote::CrossDesk,
                FitRemote::RustDesk,
                FitRemote::AskLink,
                FitRemote::ToDesk,
            ] {
                assert_eq!(
                    remote.propose(&screen, current),
                    Some(ScreenResolution {
                        width,
                        height: expected_height
                    }),
                    "{remote:?}: {width}x{height}"
                );
                screen.device.screen.uses_native_aspect_ratio = true;
                assert_eq!(remote.propose(&screen, current), Some(current));
                screen.device.screen.uses_native_aspect_ratio = false;
            }
        }
    }

    #[test]
    fn profiles_respect_landscape_insets_and_proposal_bounds() {
        let mut screen = ScreenConfig::default();
        let current = ScreenResolution {
            width: 2868,
            height: 1320,
        };
        for (remote, width) in [
            (FitRemote::FullScreen, 2868),
            (FitRemote::AskLink, 2868),
            (FitRemote::ToDesk, 2682),
            (FitRemote::CrossDesk, 2496),
            (FitRemote::RustDesk, 2496),
            (FitRemote::Uu, 2406),
        ] {
            assert_eq!(
                remote.propose(&screen, current),
                Some(ScreenResolution {
                    width,
                    height: 1320
                })
            );
        }
        screen.device.screen = crate::PhoneScreenSpec::new(1000, 4000, Some(500));
        let current = ScreenResolution::DEFAULT;
        for remote in FitRemote::ALL {
            assert_eq!(
                remote.propose(&screen, current),
                Some(ScreenResolution {
                    width: 1080,
                    height: 3240
                })
            );
            assert!(
                remote
                    .propose(
                        &screen,
                        ScreenResolution {
                            width: 4000,
                            height: 8000
                        }
                    )
                    .is_none()
            );
        }
    }

    #[test]
    fn tablet_chrome_native_panels_and_invalid_modes() {
        let mut screen = ScreenConfig::default();
        screen.device.kind = DeviceKind::Tablet;
        screen.device.screen = crate::PhoneScreenSpec::new(1640, 2360, Some(820));
        let cross = FitRemote::CrossDesk
            .propose(&screen, ScreenResolution::DEFAULT)
            .unwrap();
        let full = FitRemote::AskLink
            .propose(&screen, ScreenResolution::DEFAULT)
            .unwrap();
        assert!(cross.height < full.height);
        for remote in FitRemote::ALL {
            if remote != FitRemote::CrossDesk {
                assert_eq!(
                    remote.propose(&screen, ScreenResolution::DEFAULT),
                    Some(full)
                );
            }
        }
        screen.device.screen.uses_native_aspect_ratio = true;
        for remote in FitRemote::ALL {
            assert_eq!(
                remote.propose(&screen, ScreenResolution::DEFAULT),
                Some(full)
            );
        }
        screen.device.kind = DeviceKind::Computer;
        for remote in FitRemote::ALL {
            assert_eq!(
                remote.propose(&screen, ScreenResolution::DEFAULT),
                Some(ScreenResolution::DEFAULT)
            );
            assert!(
                remote
                    .propose(
                        &screen,
                        ScreenResolution {
                            width: 1,
                            height: 0
                        }
                    )
                    .is_none()
            );
        }
    }
}
