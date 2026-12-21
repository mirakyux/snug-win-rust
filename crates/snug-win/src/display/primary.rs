//! Primary monitor changes translate every active source by the same offset.
//! The monitor at desktop coordinate (0, 0) is the primary display.
//! https://learn.microsoft.com/windows-hardware/drivers/display/desktop-layout

use super::*;
use serde::{Deserialize, Serialize};
use snug_core::{tr, trf};
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_MODE_INFO_TYPE_TARGET, QDC_VIRTUAL_MODE_AWARE, QDC_VIRTUAL_REFRESH_RATE_AWARE,
    SDC_USE_SUPPLIED_DISPLAY_CONFIG, SDC_VALIDATE, SDC_VIRTUAL_MODE_AWARE,
    SDC_VIRTUAL_REFRESH_RATE_AWARE, SET_DISPLAY_CONFIG_FLAGS,
};
use windows::Win32::Graphics::Gdi::{
    DISPLAYCONFIG_PATH_ACTIVE, DISPLAYCONFIG_PATH_SUPPORT_VIRTUAL_MODE,
};

mod arrangement;
mod repair;
pub(super) use repair::LayoutChange;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrimaryPlan {
    display_id: u32,
    owner: String,
    original: Vec<Output>,
    /// Original non-primary screens whose exact monitor instance was owned by Snug.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    auxiliary_paths: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrimaryLayoutState {
    Original,
    Applied,
    Changed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Output {
    path: String,
    target: (u32, i32, u32),
    source: (u32, i32, u32),
    connector: Option<u32>,
    container: Option<String>,
    position: [i32; 2],
    size: [u32; 2],
    pixel_format: i32,
    rotation: i32,
    scaling: i32,
    refresh: [u32; 2],
}

fn shifted(position: [i32; 2], origin: [i32; 2]) -> Result<[i32; 2], String> {
    let offset = |a: i32, b: i32| {
        a.checked_sub(b)
            .ok_or_else(|| tr!(
                "显示坐标超出系统范围",
                "Display coordinates are outside the system limits",
                "画面の座標がシステムの上限を超えています"
            ).to_owned())
    };
    Ok([
        offset(position[0], origin[0])?,
        offset(position[1], origin[1])?,
    ])
}

impl PrimaryPlan {
    /// Check the invariants of a saved extended desktop before consulting Windows.
    pub fn validate_recovery(&self) -> Result<(), String> {
        if self.display_id >= 16
            || self.owner.len() != 32
            || !self.owner.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(tr!(
                "主屏记录中的驱动归属信息无效",
                "The main display record contains invalid driver ownership data",
                "メイン画面の記録にあるドライバーの所有権情報が無効です"
            ).into());
        }
        let mut paths = HashSet::new();
        let mut targets = HashSet::new();
        for output in &self.original {
            if output.path.trim().is_empty()
                || !paths.insert(&output.path)
                || !targets.insert(output.target)
                || output.size.contains(&0)
                || output.connector.is_some() != output.container.is_some()
                || output
                    .container
                    .as_ref()
                    .is_some_and(|id| id.trim().is_empty())
            {
                return Err(tr!(
                    "主屏记录中的活动显示路径无效",
                    "An active display path in the main display record is invalid",
                    "メイン画面の記録にあるアクティブな表示パスが無効です"
                ).into());
            }
        }
        if self.applied()? == self.original {
            return Err(tr!(
                "主屏记录未包含主屏切换",
                "The recovery file contains no change of main display",
                "復元記録にメイン画面の切り替えが含まれていません"
            ).into());
        }
        Ok(())
    }

    fn applied(&self) -> Result<Vec<Output>, String> {
        let mut target = self
            .original
            .iter()
            .filter(|out| out.connector == Some(self.display_id));
        let monitor = target.next().ok_or(tr!(
            "活动桌面中没有目标虚拟屏",
            "The target virtual display is not on the active desktop",
            "対象の仮想画面が現在のデスクトップにありません"
        ))?;
        if target.next().is_some()
            || monitor.container.is_none()
            || self.original.iter().filter(|out| out.source == monitor.source).count() != 1
            || !verified_desktop_sources(&self.original)
        {
            return Err(tr!(
                "无法唯一确定活动主屏和目标虚拟屏",
                "Cannot uniquely identify the main and target displays",
                "メイン画面と対象の仮想画面を一意に特定できません"
            ).into());
        }
        Self::translated(&self.original, monitor.position)
    }

    fn translated(outputs: &[Output], origin: [i32; 2]) -> Result<Vec<Output>, String> {
        outputs
            .iter()
            .map(|original| {
                let mut changed = original.clone();
                changed.position = shifted(original.position, origin)?;
                Ok(changed)
            })
            .collect()
    }

    fn classify(
        &self,
        current: &[Output],
        mut owner: impl FnMut(&Output) -> Result<Option<String>, String>,
    ) -> Result<PrimaryLayoutState, String> {
        let applied = self.applied()?;
        let matches = |expected: &[Output]| {
            self.original
                .iter()
                .zip(expected)
                .all(|(original, expected)| {
                    match current.iter().find(|out| out.path == original.path) {
                        Some(actual) => actual == expected,
                        None => {
                            original.position != [0, 0]
                                && original.connector.is_some()
                                && original.connector != Some(self.display_id)
                                && self.auxiliary_paths.contains(&original.path)
                        }
                    }
                })
        };
        let state = if matches(&self.original) {
            PrimaryLayoutState::Original
        } else if matches(&applied) {
            PrimaryLayoutState::Applied
        } else {
            return Ok(PrimaryLayoutState::Changed);
        };
        // A remote session can create more displays while the fixed primary is
        // already online. A physical or unowned arrival is a different desktop.
        for extra in current
            .iter()
            .filter(|out| !self.original.iter().any(|o| o.path == out.path))
        {
            if extra.connector.is_none()
                || extra.container.is_none()
                || current.iter().filter(|out| out.source == extra.source).count() != 1
                || self.original.iter().any(|o| o.connector == extra.connector)
                || owner(extra)?.is_none()
            {
                return Ok(PrimaryLayoutState::Changed);
            }
        }
        Ok(state)
    }
}

// A mirror group has several target paths, but a single desktop image and origin.
fn verified_desktop_sources(outputs: &[Output]) -> bool {
    let mut sources = HashMap::new();
    for out in outputs {
        let mode = (out.position, out.size, out.pixel_format);
        if sources.insert(out.source, mode).is_some_and(|prior| prior != mode) {
            return false;
        }
    }
    sources.values().filter(|(position, _, _)| *position == [0, 0]).count() == 1
}

/// CCD lists every target in a cloned source. GDI can collapse the primary
/// source to a single monitor and hide the connector we are about to release.
pub(super) fn can_retire_connector(id: u32) -> bool {
    let Ok((paths, modes)) = query_display_config(QDC_ONLY_ACTIVE_PATHS | QDC_VIRTUAL_MODE_AWARE)
        else { return false; };
    let mut possible_primary = Vec::new();
    let mut physical_primary = Vec::new();
    for path in &paths {
        let source = endpoint(path.sourceInfo.adapterId, path.sourceInfo.id);
        let target = endpoint(path.targetInfo.adapterId, path.targetInfo.id);
        let (index, _) = mode_indices(path);
        let position = modes.get(index).filter(|mode| {
            mode.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE && endpoint(mode.adapterId, mode.id) == source
        }).map(|mode| {
            let point = unsafe { mode.Anonymous.sourceMode.position };
            [point.x, point.y]
        });
        if position.is_some_and(|point| point != [0, 0]) { continue; }
        let mut info = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
        info.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            size: std::mem::size_of_val(&info) as u32,
            adapterId: path.targetInfo.adapterId,
            id: path.targetInfo.id,
        };
        let interface = if unsafe { DisplayConfigGetDeviceInfo(&mut info.header) } == 0 {
            from_wide(&info.monitorDevicePath)
        } else {
            String::new()
        };
        if !primary_path_excludes_connector(&interface, id, virtual_display_id_from_device_path) {
            possible_primary.push((source, target));
        } else if path.flags & DISPLAYCONFIG_PATH_ACTIVE != 0 && path.targetInfo.targetAvailable.as_bool()
            && physical_target(path, &interface)
        {
            physical_primary.push((source, target));
        }
    }
    removal_preserves_primary(&possible_primary, &physical_primary)
}

fn removal_preserves_primary(possible: &[(Endpoint, Endpoint)], physical: &[(Endpoint, Endpoint)]) -> bool {
    possible.iter().all(|(source, target)| {
        physical.iter().any(|(other_source, other_target)| other_source == source && other_target != target)
    })
}

fn primary_path_excludes_connector(interface: &str, id: u32, read_id: impl FnOnce(&str) -> Option<u32>) -> bool {
    if interface.is_empty() { return false; }
    if !interface.get(..CHERRY_MONITOR_INTERFACE_PREFIX.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(CHERRY_MONITOR_INTERFACE_PREFIX))
    {
        return true;
    }
    read_id(interface).is_some_and(|connector| connector != id)
}

struct NativeDesktop {
    paths: Vec<DISPLAYCONFIG_PATH_INFO>,
    modes: Vec<DISPLAYCONFIG_MODE_INFO>,
    outputs: Vec<Output>,
    modifiers: SET_DISPLAY_CONFIG_FLAGS,
}

type Endpoint = (u32, i32, u32);

enum ActiveDesktop {
    Resolved(NativeDesktop),
    Cloned(Vec<(Endpoint, Endpoint)>),
}

/// A cloned source drives multiple distinct, available targets. An incomplete
/// CCD sample is not evidence that the user changed the desktop.
fn clone_paths(
    paths: &[DISPLAYCONFIG_PATH_INFO],
) -> Result<Option<Vec<(Endpoint, Endpoint)>>, String> {
    let mut connections = Vec::with_capacity(paths.len());
    let mut targets = HashSet::new();
    let mut sources = HashSet::new();
    for path in paths {
        let source = endpoint(path.sourceInfo.adapterId, path.sourceInfo.id);
        let target = endpoint(path.targetInfo.adapterId, path.targetInfo.id);
        if path.flags & DISPLAYCONFIG_PATH_ACTIVE == 0
            || !path.targetInfo.targetAvailable.as_bool()
            || !targets.insert(target)
        {
            return Err(tr!(
                "Windows 的活动显示路径尚未稳定",
                "Windows is still configuring active displays",
                "Windows が使用中の画面を構成しています"
            ).into());
        }
        sources.insert(source);
        connections.push((source, target));
    }
    if sources.len() == connections.len() {
        return Ok(None);
    }
    connections.sort_unstable();
    Ok(Some(connections))
}

fn mode_indices(path: &DISPLAYCONFIG_PATH_INFO) -> (usize, usize) {
    let source = unsafe { path.sourceInfo.Anonymous.modeInfoIdx };
    let target = unsafe { path.targetInfo.Anonymous.modeInfoIdx };
    if path.flags & DISPLAYCONFIG_PATH_SUPPORT_VIRTUAL_MODE != 0 {
        ((source >> 16) as usize, (target >> 16) as usize)
    } else {
        (source as usize, target as usize)
    }
}

fn endpoint(adapter: LUID, id: u32) -> (u32, i32, u32) {
    (adapter.LowPart, adapter.HighPart, id)
}

pub(super) fn capture_anchor(frame: Rect) -> Option<snug_core::record::DisplayAnchor> {
    let desktop = NativeDesktop::read().ok()?;
    let center = frame.center();
    let out = desktop.outputs.iter().find(|out| {
        let [x, y] = out.position.map(f64::from);
        center.x >= x && center.y >= y && center.x < x + f64::from(out.size[0])
            && center.y < y + f64::from(out.size[1])
    })?;
    Some(snug_core::record::DisplayAnchor {
        path: out.path.clone(), instance: out.container.clone(), origin: out.position,
    })
}

pub(super) fn anchor_offset(anchor: &snug_core::record::DisplayAnchor) -> Option<[i32; 2]> {
    let desktop = NativeDesktop::read().ok()?;
    let out = desktop.outputs.iter().find(|out| out.path == anchor.path && out.container == anchor.instance)?;
    shifted(out.position, anchor.origin).ok()
}

impl NativeDesktop {
    fn read() -> Result<Self, String> {
        match Self::inspect()? {
            ActiveDesktop::Resolved(desktop) => Ok(desktop),
            ActiveDesktop::Cloned(_) => Err(tr!(
                "Windows 未提供复制显示组的完整源模式",
                "Windows did not provide the full source mode for mirrored displays",
                "Windows から複製画面の完全なソースモードを取得できません"
            ).into()),
        }
    }

    fn inspect() -> Result<ActiveDesktop, String> {
        let flags = QDC_ONLY_ACTIVE_PATHS | QDC_VIRTUAL_MODE_AWARE;
        let mut modifiers = SDC_VIRTUAL_MODE_AWARE | SDC_VIRTUAL_REFRESH_RATE_AWARE;
        // Windows 10 does not support the Windows 11 dynamic-refresh-rate flag.
        let result = match query_display_config(flags | QDC_VIRTUAL_REFRESH_RATE_AWARE) {
            Err(87) => {
                modifiers = SDC_VIRTUAL_MODE_AWARE;
                query_display_config(flags)
            }
            result => result,
        };
        let (paths, modes) = result.map_err(|e| trf!(
            "无法读取活动显示路径（Windows {e}）",
            "Cannot read active display paths (Windows {e})",
            "使用中の表示パスを読み取れません（Windows {e}）"
        ))?;
        let clone = clone_paths(&paths)?;
        match (Self::from_paths(paths, modes, modifiers), clone) {
            (Ok(desktop), _) => Ok(ActiveDesktop::Resolved(desktop)),
            (Err(_), Some(paths)) => Ok(ActiveDesktop::Cloned(paths)),
            (Err(error), None) => Err(error),
        }
    }

    fn from_paths(
        paths: Vec<DISPLAYCONFIG_PATH_INFO>,
        modes: Vec<DISPLAYCONFIG_MODE_INFO>,
        modifiers: SET_DISPLAY_CONFIG_FLAGS,
    ) -> Result<Self, String> {
        let mut outputs = Vec::with_capacity(paths.len());
        let mut interfaces = HashSet::new();
        for path in &paths {
            let source = endpoint(path.sourceInfo.adapterId, path.sourceInfo.id);
            let target = endpoint(path.targetInfo.adapterId, path.targetInfo.id);
            let (si, ti) = mode_indices(path);
            let source_mode = modes
                .get(si)
                .filter(|m| {
                    m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE
                        && endpoint(m.adapterId, m.id) == source
                })
                .ok_or(tr!(
                    "无法核实活动显示源模式",
                    "Cannot verify the active display source mode",
                    "使用中の画面のソースモードを確認できません"
                ))?;
            modes
                .get(ti)
                .filter(|m| {
                    m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_TARGET
                        && endpoint(m.adapterId, m.id) == target
                })
                .ok_or(tr!(
                    "无法核实活动显示目标模式",
                    "Cannot verify the active display target mode",
                    "使用中の画面のターゲットモードを確認できません"
                ))?;
            let mode = unsafe { source_mode.Anonymous.sourceMode };
            let mut info = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            info.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                size: std::mem::size_of_val(&info) as u32,
                adapterId: path.targetInfo.adapterId,
                id: path.targetInfo.id,
            };
            if unsafe { DisplayConfigGetDeviceInfo(&mut info.header) } != 0 {
                return Err(tr!(
                    "Windows 未能提供活动显示器身份",
                    "Windows could not identify an active monitor",
                    "Windows が使用中のモニターを識別できません"
                ).into());
            }
            let interface = from_wide(&info.monitorDevicePath).to_lowercase();
            if interface.is_empty() || !interfaces.insert(interface.clone()) {
                return Err(tr!(
                    "活动显示路径为空或不唯一",
                    "An active display path is missing or duplicated",
                    "使用中の表示パスが空または重複しています"
                ).into());
            }
            let connector = virtual_display_id_from_device_path(&interface);
            let container = if connector.is_some() {
                Some(
                    super::primary_identity::monitor_container_id(&interface)
                        .ok_or(tr!(
                            "无法确认虚拟屏的本次设备实例",
                            "Cannot identify the current virtual display device instance",
                            "現在の仮想画面のデバイスインスタンスを確認できません"
                        ))?,
                )
            } else {
                if cherry_monitor_registry_instance(&interface).is_some() {
                    return Err(tr!(
                        "无法确认活动虚拟屏的归属编号",
                        "Cannot verify the active virtual display’s connector ID",
                        "使用中の仮想画面のコネクター ID を確認できません"
                    ).into());
                }
                None
            };
            outputs.push(Output {
                path: interface,
                source,
                target,
                connector,
                container,
                position: [mode.position.x, mode.position.y],
                size: [mode.width, mode.height],
                pixel_format: mode.pixelFormat.0,
                rotation: path.targetInfo.rotation.0,
                scaling: path.targetInfo.scaling.0,
                refresh: [
                    path.targetInfo.refreshRate.Numerator,
                    path.targetInfo.refreshRate.Denominator,
                ],
            });
        }
        if !verified_desktop_sources(&outputs) {
            return Err(tr!(
                "Windows 当前没有唯一的主屏",
                "Windows has no unique main display",
                "Windows のメイン画面が一つに定まりません"
            ).into());
        }
        outputs.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        Ok(Self {
            paths,
            modes,
            outputs,
            modifiers,
        })
    }

    fn submit(
        &mut self,
        desired: &[Output],
        action: SET_DISPLAY_CONFIG_FLAGS,
    ) -> Result<(), String> {
        // Only mutate the source origins in a freshly queried native array. All target
        // timings, virtual desktop images, refresh-rate flags and path priorities survive.
        for path in &self.paths {
            let source = endpoint(path.sourceInfo.adapterId, path.sourceInfo.id);
            let dest = desired
                .iter()
                .find(|out| out.source == source)
                .ok_or(tr!("活动显示源已变化", "The active display source changed", "使用中の表示ソースが変わりました"))?;
            let (si, _) = mode_indices(path);
            let mode = unsafe { &mut self.modes[si].Anonymous.sourceMode };
            mode.position = POINTL {
                x: dest.position[0],
                y: dest.position[1],
            };
        }
        let flags = self.modifiers | SDC_USE_SUPPLIED_DISPLAY_CONFIG | action;
        let status = unsafe { SetDisplayConfig(Some(&self.paths), Some(&self.modes), flags) };
        if status != 0 {
            return Err(trf!(
                "Windows 显示配置请求失败（{status}）",
                "Windows rejected the display configuration ({status})",
                "Windows のディスプレイ構成に失敗しました（{status}）"
            ));
        }
        Ok(())
    }
}

impl PhoneScreen<WinDisplay, VddClient> {
    fn verified_primary_owner(&mut self, output: &Output) -> Result<Option<String>, String> {
        let (Some(id), Some(container)) = (output.connector, output.container.as_ref()) else {
            return Ok(None);
        };
        if self
            .primary_containers
            .get(&id)
            .is_some_and(|bound| bound != container)
        {
            return Ok(None);
        }
        let owner = match self.owners.get(&id) {
            Some(owner) => Some(owner.clone()),
            None => self
                .owned
                .as_ref()
                .ok_or(tr!(
                    "找不到虚拟屏归属记录",
                    "The virtual display ownership record is missing",
                    "仮想画面の所有権の記録が見つかりません"
                ))?
                .try_owner(id)
                .map_err(|e| trf!(
                    "读取虚拟屏归属失败：{e}",
                    "Could not read virtual display ownership: {e}",
                    "仮想画面の所有権を読み取れません：{e}"
                ))?,
        };
        let Some(owner) = owner else { return Ok(None) };
        self.ipc
            .verify_owner(id, Some(&owner))
            .map_err(|e| trf!(
                "驱动无法确认虚拟屏归属：{e}",
                "The driver could not verify virtual display ownership: {e}",
                "ドライバーが仮想画面の所有権を確認できません：{e}"
            ))?;
        Ok(Some(owner))
    }
}

/// Bind the new connector to the native monitor instance seen on its confirmed
/// source when create finishes. Recycled numeric connectors cannot supply this GUID.
pub(super) fn ready_container(monitor: &MonitorSnapshot) -> Option<String> {
    let id = monitor.virtual_display_id?;
    let source = (
        monitor.adapter_id.low_part,
        monitor.adapter_id.high_part,
        monitor.source_id,
    );
    let desktop = NativeDesktop::read().ok()?;
    let mut matches = desktop
        .outputs
        .into_iter()
        .filter(|out| out.connector == Some(id));
    let output = matches.next()?;
    if matches.next().is_some() || output.source != source {
        return None;
    }
    output.container
}

impl WinPhoneDisplays {
    /// Capture the complete active layout before writing a recovery journal.
    pub fn plan_primary(&self, display_id: u32) -> Result<Option<PrimaryPlan>, String> {
        self.with_ops(|screen| {
            if !screen.owners.contains_key(&display_id) {
                return Err(tr!(
                    "选定的虚拟屏尚未在本次运行中就绪",
                    "The selected virtual display is not ready in this session",
                    "選択した仮想画面はこのセッションでまだ使用できません"
                ).into());
            }
            let original = NativeDesktop::read()?.outputs;
            let pinned = screen
                .primary_containers
                .get(&display_id)
                .ok_or(tr!(
                    "建屏时未能核实该虚拟屏的设备实例",
                    "Could not identify the device instance when creating the virtual display",
                    "仮想画面の作成時にデバイスインスタンスを確認できませんでした"
                ))?;
            let target = original
                .iter()
                .find(|out| {
                    out.connector == Some(display_id) && out.container.as_ref() == Some(pinned)
                })
                .ok_or(tr!(
                    "虚拟屏与建屏时的设备实例不一致",
                    "The virtual display device instance has changed since creation",
                    "仮想画面のデバイスインスタンスが作成時と異なります"
                ))?;
            let owner = screen
                .verified_primary_owner(target)?
                .ok_or(tr!("无法核实虚拟屏归属", "Cannot verify virtual display ownership", "仮想画面の所有権を確認できません"))?;
            let mut auxiliary_paths = Vec::new();
            for out in &original {
                if out.connector.is_some()
                    && out.connector != Some(display_id)
                    && out.position != [0, 0]
                    && original.iter().filter(|other| other.source == out.source).count() == 1
                    && screen.verified_primary_owner(out)?.is_some()
                {
                    auxiliary_paths.push(out.path.clone());
                }
            }
            let plan = PrimaryPlan {
                display_id,
                owner,
                original,
                auxiliary_paths,
            };
            let desired = plan.applied()?;
            Ok((desired != plan.original).then_some(plan))
        })
    }

    pub fn primary_layout_state(&self, plan: &PrimaryPlan) -> Result<PrimaryLayoutState, String> {
        self.with_ops(|screen| match NativeDesktop::inspect()? {
            ActiveDesktop::Resolved(desktop) => {
                plan.classify(&desktop.outputs, |out| screen.verified_primary_owner(out))
            }
            ActiveDesktop::Cloned(first) => match NativeDesktop::inspect()? {
                ActiveDesktop::Cloned(second) if first == second => {
                    let mut previous: Vec<_> = plan.original.iter().map(|out| (out.source, out.target)).collect();
                    previous.sort_unstable();
                    if previous == second {
                        Err(tr!(
                            "等待 Windows 提供复制显示组的源模式",
                            "Waiting for Windows to report the source mode for mirrored displays",
                            "Windows が複製画面のソースモードを返すのを待っています"
                        ).into())
                    } else {
                        Ok(PrimaryLayoutState::Changed)
                    }
                }
                _ => Err(tr!(
                    "Windows 正在更改复制显示布局",
                    "Windows is changing the mirrored display layout",
                    "Windows が複製画面の配置を変更しています"
                ).into()),
            },
        })
    }

    /// Validate with Windows, re-read the live topology and recheck the owner under
    /// the display operation lock before submitting once. Windows exposes no
    /// cross-process topology lock; the subsequent readback verifies the outcome.
    pub fn apply_primary(&self, plan: &PrimaryPlan, restore: bool) -> Result<(), String> {
        self.with_ops(|screen| {
            apply_checked(
                plan,
                restore,
                |out| screen.verified_primary_owner(out),
                NativeDesktop::read,
                |mut desktop, desired, flags| desktop.submit(desired, flags),
            )
        })
    }
}

fn apply_checked(
    plan: &PrimaryPlan,
    restore: bool,
    mut owner: impl FnMut(&Output) -> Result<Option<String>, String>,
    mut read: impl FnMut() -> Result<NativeDesktop, String>,
    mut submit: impl FnMut(NativeDesktop, &[Output], SET_DISPLAY_CONFIG_FLAGS) -> Result<(), String>,
) -> Result<(), String> {
    let desktop = read()?;
    let expected = desktop.outputs.clone();
    let desired = if restore {
        match plan.classify(&expected, &mut owner)? {
            PrimaryLayoutState::Original => return Ok(()),
            PrimaryLayoutState::Changed => return Err(tr!(
                "活动显示布局已改变，已保留当前设置",
                "The layout changed. Your current display settings were kept",
                "画面配置が変わったため、現在の設定を維持しました"
            ).into()),
            PrimaryLayoutState::Applied => {
                let old_primary = plan
                    .original
                    .iter()
                    .find(|out| out.position == [0, 0])
                    .ok_or(tr!(
                        "未记录原系统主屏",
                        "The original main display was not recorded",
                        "元のメイン画面が記録されていません"
                    ))?;
                let live_origin = expected
                    .iter()
                    .find(|out| out.path == old_primary.path)
                    .ok_or(tr!("找不到原系统主屏", "Cannot find the original main display", "元のメイン画面が見つかりません"))?
                    .position;
                PrimaryPlan::translated(&expected, live_origin)?
            }
        }
    } else {
        let desired = plan.applied()?;
        if expected == desired {
            return Ok(());
        }
        if expected != plan.original {
            return Err(tr!(
                "活动显示布局已改变，已保留当前设置",
                "The layout changed. Your current display settings were kept",
                "画面配置が変わったため、現在の設定を維持しました"
            ).into());
        }
        desired
    };
    let pinned = expected
        .iter()
        .find(|out| out.connector == Some(plan.display_id))
        .ok_or(tr!("找不到指定的系统主屏", "Cannot find the selected main display", "指定したメイン画面が見つかりません"))?;
    if owner(pinned)?.as_ref() != Some(&plan.owner) {
        return Err(tr!(
            "原虚拟屏的驱动归属已变化",
            "The original virtual display changed owners",
            "元の仮想画面の所有者が変わりました"
        ).into());
    }
    submit(desktop, &desired, SDC_VALIDATE)?;
    if owner(pinned)?.as_ref() != Some(&plan.owner) {
        return Err(tr!(
            "原虚拟屏的驱动归属已变化",
            "The original virtual display changed owners",
            "元の仮想画面の所有者が変わりました"
        ).into());
    }
    let fresh = read()?;
    if fresh.outputs != expected
        || restore && plan.classify(&fresh.outputs, &mut owner)? != PrimaryLayoutState::Applied
    {
        return Err(tr!(
            "验证期间活动显示布局已变化",
            "The display layout changed during verification",
            "確認中に画面配置が変わりました"
        ).into());
    }
    submit(fresh, &desired, SDC_APPLY)?;
    if read()?.outputs != desired {
        return Err(tr!(
            "Windows 应用后的显示布局尚未确认",
            "Windows has not confirmed the new display layout",
            "Windows で変更後の画面配置をまだ確認できません"
        ).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    pub(super) fn output(index: u32, position: [i32; 2], connector: Option<u32>) -> Output {
        Output {
            path: format!("monitor-{index}"),
            target: (2, 0, index),
            source: (2, 0, index),
            connector,
            container: connector.map(|_| "instance-A".into()),
            position,
            size: [1920, 1080],
            pixel_format: 3,
            rotation: 1,
            scaling: 1,
            refresh: [60, 1],
        }
    }

    #[test]
    fn primary_clone_targets_can_only_exclude_provably_distinct_connectors() {
        let physical = r"\\?\DISPLAY#DEL428B#first";
        let virtual_path = format!("{CHERRY_MONITOR_INTERFACE_PREFIX}second{CHERRY_MONITOR_INTERFACE_SUFFIX}");
        assert!(primary_path_excludes_connector(physical, 2, |_| panic!("unrelated target")));
        assert!(primary_path_excludes_connector(&virtual_path, 2, |_| Some(1)));
        assert!(!primary_path_excludes_connector(&virtual_path, 2, |_| Some(2)));
        assert!(!primary_path_excludes_connector(&virtual_path, 2, |_| None));
        assert!(!primary_path_excludes_connector("", 2, |_| panic!("unidentified target")));
    }

    #[test]
    fn sole_virtual_primary_waits_but_its_physical_clone_can_stay_online() {
        let source = (4, 0, 1);
        let virtual_target = (5, 0, 7);
        let physical_target = (4, 0, 3);
        let possible = [(source, virtual_target)];
        assert!(!removal_preserves_primary(&possible, &[]));
        assert!(removal_preserves_primary(&possible, &[(source, physical_target)]));
        assert!(!removal_preserves_primary(&possible, &[((4, 0, 2), physical_target)]));
        assert!(!removal_preserves_primary(&possible, &[(source, virtual_target)]));
        assert!(removal_preserves_primary(&[], &[]), "offline connector");
    }

    fn plan() -> PrimaryPlan {
        PrimaryPlan {
            display_id: 0,
            owner: "owner".into(),
            auxiliary_paths: Vec::new(),
            original: vec![
                output(0, [0, 0], None),
                output(1, [-1920, -20], Some(0)),
                output(2, [1920, 100], None),
            ],
        }
    }

    fn run(
        plan: &PrimaryPlan,
        restore: bool,
        mut owners: VecDeque<&str>,
        mut readings: VecDeque<Vec<Output>>,
    ) -> (Result<(), String>, Vec<u32>) {
        let mut writes = Vec::new();
        let result = apply_checked(
            plan,
            restore,
            |_| Ok(Some(owners.pop_front().unwrap().into())),
            || {
                Ok(NativeDesktop {
                    paths: vec![],
                    modes: vec![],
                    modifiers: SDC_VIRTUAL_MODE_AWARE,
                    outputs: readings.pop_front().expect("unexpected native read"),
                })
            },
            |_, _, flag| {
                writes.push(flag.0);
                Ok(())
            },
        );
        (result, writes)
    }

    #[test]
    fn translates_all_sources_and_recovers_original_primary_after_restart() {
        let p = plan();
        let copy: PrimaryPlan = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
        let changed = copy.applied().unwrap();
        let positions: Vec<_> = changed.iter().map(|o| o.position).collect();
        assert_eq!(positions, vec![[1920, 20], [0, 0], [3840, 120]]);
        for restore in [false, true] {
            let (from, to) = if restore {
                (&changed, &p.original)
            } else {
                (&p.original, &changed)
            };
            let (result, writes) = run(
                &copy,
                restore,
                ["owner", "owner"].into(),
                [from.clone(), from.clone(), to.clone()].into(),
            );
            assert!(result.is_ok());
            assert_eq!(writes, [SDC_VALIDATE.0, SDC_APPLY.0]);
            let (result, writes) = run(&copy, restore, [].into(), [to.clone()].into());
            assert!(result.is_ok() && writes.is_empty());
        }
    }

    #[test]
    fn never_submits_after_recycled_device_or_manual_layout_change() {
        let p = plan();
        let applied = p.applied().unwrap();
        let mut recycled = applied.clone();
        recycled[1].container = Some("another-generation".into());
        let mut moved = applied.clone();
        moved[2].position[1] += 1;
        for changed in [recycled, moved] {
            let (result, writes) = run(
                &p,
                true,
                ["owner", "owner"].into(),
                [applied.clone(), changed].into(),
            );
            assert!(result.is_err());
            assert_eq!(writes, [SDC_VALIDATE.0]);
        }
        let (result, writes) = run(
            &p,
            false,
            ["owner", "another"].into(),
            [p.original.clone()].into(),
        );
        assert!(result.is_err());
        assert_eq!(writes, [SDC_VALIDATE.0]);
        let (result, writes) = run(
            &p,
            false,
            ["owner", "owner"].into(),
            [p.original.clone(), p.original.clone(), p.original.clone()].into(),
        );
        assert!(result.is_err());
        assert_eq!(writes, [SDC_VALIDATE.0, SDC_APPLY.0]);
    }

    #[test]
    fn mirrored_primary_keeps_both_targets_and_translates_as_one_source() {
        let mut p = plan();
        p.owner = "0123456789abcdef0123456789abcdef".into();
        let mut mirror = p.original[0].clone();
        mirror.path = "mirror".into();
        mirror.target.2 = 88;
        p.original.push(mirror);
        p.validate_recovery().unwrap();
        let applied = p.applied().unwrap();
        assert_eq!(applied[0].source, applied[3].source);
        assert_eq!(applied[0].position, applied[3].position);
        assert_ne!(applied[0].target, applied[3].target);
        for restore in [false, true] {
            let (from, to) = if restore { (&applied, &p.original) } else { (&p.original, &applied) };
            let (result, writes) = run(&p, restore, [p.owner.as_str(), p.owner.as_str()].into(),
                [from.clone(), from.clone(), to.clone()].into());
            result.unwrap();
            assert_eq!(writes, [SDC_VALIDATE.0, SDC_APPLY.0]);
        }
        p.original[3].source = p.original[1].source;
        p.original[3].position = p.original[1].position;
        assert!(p.applied().is_err(), "a mirrored virtual source cannot identify an independent target");
    }

    #[test]
    fn restores_the_original_primary_across_owned_auxiliary_arrivals_and_removals() {
        let mut p = plan();
        let old_aux = output(3, [3840, 100], Some(1));
        p.auxiliary_paths.push(old_aux.path.clone());
        p.original.push(old_aux);
        let mut live = p.applied().unwrap();
        live.pop();
        let mut new_aux = output(4, [3840, -960], Some(2));
        live.push(new_aux.clone());
        assert_eq!(
            p.classify(&live, |_| Ok(Some("new".into()))).unwrap(),
            PrimaryLayoutState::Applied
        );
        assert_eq!(
            p.classify(&live, |_| Ok(None)).unwrap(),
            PrimaryLayoutState::Changed
        );
        let mut restored = p.original[..3].to_vec();
        new_aux.position = [1920, -980];
        restored.push(new_aux);
        let (result, writes) = run(
            &p,
            true,
            ["new", "owner", "owner", "new"].into(),
            [live.clone(), live.clone(), restored.clone()].into(),
        );
        assert_eq!(result, Ok(()));
        assert_eq!(writes, [SDC_VALIDATE.0, SDC_APPLY.0]);
        assert_eq!(
            p.classify(&restored, |_| Ok(Some("new".into()))).unwrap(),
            PrimaryLayoutState::Original
        );
        // A display that changes position during Windows validation invalidates the write.
        let mut moved = live.clone();
        moved.last_mut().unwrap().position[1] -= 1;
        let (result, writes) = run(
            &p,
            true,
            ["new", "owner", "owner"].into(),
            [live.clone(), moved].into(),
        );
        assert!(result.is_err());
        assert_eq!(writes, [SDC_VALIDATE.0]);
        for removed in [0, 1, 2] {
            let mut incomplete = live.clone();
            incomplete.remove(removed);
            assert_eq!(
                p.classify(&incomplete, |_| panic!()).unwrap(),
                PrimaryLayoutState::Changed
            );
        }
        live.push(output(5, [-3840, -40], None));
        assert_eq!(
            p.classify(&live, |_| Ok(Some("new".into()))).unwrap(),
            PrimaryLayoutState::Changed
        );
    }

    #[test]
    fn rejects_ambiguous_connectors_or_coordinates_outside_signed_range() {
        let mut p = plan();
        p.original[1].position = [i32::MIN, 0];
        assert!(p.applied().is_err());
        p = plan();
        p.original[2].connector = Some(0);
        assert!(p.applied().is_err());
    }

    #[test]
    fn understands_legacy_and_virtual_aware_mode_indices() {
        let mut path = DISPLAYCONFIG_PATH_INFO::default();
        path.sourceInfo.Anonymous.modeInfoIdx = 2;
        path.targetInfo.Anonymous.modeInfoIdx = 3;
        assert_eq!(mode_indices(&path), (2, 3));
        path.flags = DISPLAYCONFIG_PATH_SUPPORT_VIRTUAL_MODE;
        path.sourceInfo.Anonymous.modeInfoIdx = 2 << 16 | 0xffff;
        path.targetInfo.Anonymous.modeInfoIdx = 3 << 16 | 5;
        assert_eq!(mode_indices(&path), (2, 3));
    }

    #[test]
    fn clone_detection_requires_distinct_online_targets_sharing_a_source() {
        let mut first = DISPLAYCONFIG_PATH_INFO::default();
        first.flags = DISPLAYCONFIG_PATH_ACTIVE;
        first.targetInfo.targetAvailable = true.into();
        let mut second = first;
        second.targetInfo.id = 1;
        let signature = clone_paths(&[first, second]).unwrap().unwrap();
        assert_eq!(clone_paths(&[second, first]).unwrap(), Some(signature));
        assert!(clone_paths(&[first, first]).is_err());
        second.sourceInfo.id = 1;
        assert!(clone_paths(&[first, second]).unwrap().is_none());
        second.sourceInfo.id = 0;
        second.targetInfo.targetAvailable = false.into();
        assert!(clone_paths(&[first, second]).is_err());
    }

    #[test]
    #[ignore = "requires a local Windows extended desktop with a secondary Snug display; calls SDC_VALIDATE only"]
    fn windows_validates_virtual_primary_without_applying_it() {
        let mut desktop = NativeDesktop::read().unwrap();
        let expected = desktop.outputs.clone();
        let display_id = expected
            .iter()
            .find(|out| out.position != [0, 0] && out.connector.is_some())
            .and_then(|out| out.connector)
            .expect("requires a secondary Snug display");
        let plan = PrimaryPlan {
            display_id,
            original: expected.clone(),
            owner: String::new(),
            auxiliary_paths: Vec::new(),
        };
        let desired = plan.applied().unwrap();
        assert_ne!(desired, expected);
        desktop.submit(&desired, SDC_VALIDATE).unwrap();
        assert_eq!(NativeDesktop::read().unwrap().outputs, expected);
    }
}
