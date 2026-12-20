use std::{io::Write, path::{Path, PathBuf}, sync::OnceLock};
use windows::{
    core::w,
    Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONWARNING, MB_OK},
};

pub const ORIGIN: &str = "https://luma.invalid/";
static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();

pub fn log(stage: &str) {
    let Some(path) = LOG_PATH.get() else { return };
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
    {
        let _ = writeln!(f, "{stage}");
    }
}
pub fn begin(runtime_dir: &Path, safe: bool) {
    let path = LOG_PATH.get_or_init(|| runtime_dir.join("startup.log"));
    let _ = std::fs::write(path, format!("Vertune {} safe={safe}\n", env!("CARGO_PKG_VERSION")));
}

pub fn profile_unavailable(already_open: bool) {
    let message = if already_open {
        w!("Vertune уже запущен с этим профилем. Переключитесь в открытое окно или закройте его и повторите запуск. Приватное окно доступно отдельно.")
    } else {
        w!("Не удалось занять профиль Vertune. Данные не изменены. Проверьте доступ к папке профиля и повторите запуск.")
    };
    unsafe {
        let _ = MessageBoxW(None, message, w!("Vertune — профиль"), MB_ICONWARNING | MB_OK);
    }
}
pub fn alert() {
    unsafe {
        let _=MessageBoxW(None,w!("Интерфейс Vertune не загрузился. Закройте окно сочетанием Alt+F4 и попробуйте SafeMode.cmd. Журнал запуска находится в файле startup.log в каталоге профиля."),w!("Vertune — ошибка запуска"),MB_ICONWARNING|MB_OK);
    }
}
