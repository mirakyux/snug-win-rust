//! Read the controlled host's visible AskLink floating bar or collapsed ball.

use crate::crossdesk::CrossDeskActivity;
use crate::window::{WinDesktop, WindowApi, WindowProbe};

const HOST_IMAGES: [&str; 5] = [
    "AskLink.exe",
    "AskLinkHost.exe",
    "AskLinkServer.exe",
    "AskLinkService.exe",
    "AskLinkDaemon.exe",
];

fn host_image(name: &str) -> bool {
    HOST_IMAGES.iter().any(|n| name.eq_ignore_ascii_case(n))
}

fn controlled_overlay(w: &WindowProbe) -> bool {
    // Windows AskLink 4.4's top-level tool window and native overlay. Other
    // Qt topmost windows (tooltips, popups, login/viewer) are not sessions.
    let class = &w.class;
    let qt_tool = class
        .strip_prefix("Qt")
        .and_then(|s| s.strip_suffix("QWindowTool"))
        .is_some_and(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()));
    let expected = class == "AskLinkOverlay"
        || qt_tool && matches!(w.title.as_str(), "" | "连连控" | "AskLink");
    w.visible
        && !w.on_other_desktop
        && !w.minimized
        && w.cloak_flags == 0
        && (w.ex_style & 0x8) != 0
        && expected
        && (24.0..=760.0).contains(&w.rect.width)
        && (24.0..=320.0).contains(&w.rect.height)
}

pub fn host_present() -> bool {
    crate::process::snapshot()
        .into_iter()
        .any(|(_, name)| host_image(&name))
}

pub fn sample() -> CrossDeskActivity {
    let processes = crate::process::snapshot();
    if processes.is_empty() {
        return CrossDeskActivity::Unknown;
    }
    for (pid, _) in processes.into_iter().filter(|(_, name)| host_image(name)) {
        // EnumWindows returns windows on the caller's desktop. Confirm the image
        // again after enumeration in case the process has exited and its PID was reused.
        if WinDesktop.probes_of(pid).iter().any(controlled_overlay)
            && WinDesktop
                .process_meta(pid)
                .app_id
                .as_deref()
                .is_some_and(host_image)
        {
            return CrossDeskActivity::Active;
        }
    }
    CrossDeskActivity::Inactive
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters_viewer_tooltips_and_hidden_or_unrelated_tools() {
        let mut w = WindowProbe::new(
            1,
            3,
            "Qt652QWindowTool",
            "连连控",
            snug_core::Rect::new(0., 0., 270., 108.),
        );
        w.ex_style = 8;
        assert!(controlled_overlay(&w));
        w.class = "tooltips_class32".into();
        assert!(!controlled_overlay(&w));
        w.class = "AskLinkOverlay".into();
        w.cloak_flags = 2;
        assert!(!controlled_overlay(&w));
        w.cloak_flags = 0;
        w.minimized = true;
        assert!(!controlled_overlay(&w));
        w.minimized = false;
        w.rect.width = 1280.;
        assert!(!controlled_overlay(&w));
        assert!(!host_image("AskLinkViewer.exe"));
    }
}
