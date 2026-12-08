//! COM 初始化。给 GUI 主线程用：`IShellItemImageFactory` 这类 shell COM 接口在
//! 没初始化的线程上会直接返回 `CO_E_NOTINITIALIZED`，而 eframe/winit 不会替我们初始化。
//!
//! 每次成功调用都增加当前线程的 COM 初始化计数，包括返回 `S_FALSE` 的重复初始化。

use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};

/// 把当前线程初始化为单线程套间（STA）。
///
/// 返回 `true` 时需要在同一线程用 [`uninit`] 释放这次引用。
pub fn init_sta() -> bool {
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() }
}

/// 与返回 `true` 的 [`init_sta`] 配对释放。
pub fn uninit() {
    unsafe { CoUninitialize() };
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::COINIT_MULTITHREADED;

    #[test]
    fn repeated_sta_initialization_releases_both_references() {
        std::thread::spawn(|| {
            assert!(init_sta());
            assert!(init_sta());
            uninit();
            uninit();
            assert!(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok());
            uninit();
        }).join().unwrap();
    }
}
