#![no_main]

use std::ffi::CStr;
use std::fmt::Write;
use std::fs;
use std::io::{self, Read, Write as _};
use std::path::{Path, PathBuf};
use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

const APP_ID: &str = "1384160";
const DEFAULT_PATH: &str = r"C:\Program Files (x86)\Steam\steamapps\common\GUILTY GEAR STRIVE";

const READ_ERR: i32 = 1i32;
const INVALID_ARG: i32 = 2i32;
const MOD_FOLDER_CREAT_ERR: i32 = 3i32;
const NO_PAKS_FOLDER: i32 = 4i32;
const GAME_MOD_FOLDER_CREAT_ERR: i32 = 5i32;
const NO_SIG: i32 = 6i32;
const BAD_SIG: i32 = 7i32;
const NO_MODS: i32 = 8i32;

enum InputType {
    Indices,
    All,
    None,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetStdHandle(nStdHandle: u32) -> *mut core::ffi::c_void;
    fn GetConsoleMode(hConsoleHandle: *mut core::ffi::c_void, lpMode: *mut u32) -> i32;
    fn SetConsoleMode(hConsoleHandle: *mut core::ffi::c_void, dwMode: u32) -> i32;
}

#[unsafe(no_mangle)]
extern "C" fn main(argc: i32, argv: *const *const i8) -> i32 {
    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    const ENABLE_PROCESSED_OUTPUT: u32 = 0x0001;
    const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;
    unsafe {
        let handle = GetStdHandle(STD_OUTPUT_HANDLE);
        let mut mode = 0;
        if GetConsoleMode(handle, &mut mode) != 0 {
            SetConsoleMode(
                handle,
                mode | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING,
            );
        }
    }

    let src_folder = if argc < 2 {
        Path::new("./mods")
    } else {
        let arg1 = unsafe { CStr::from_ptr(*argv.add(1)) };
        match arg1.to_str() {
            Ok(s) => Path::new(s),
            Err(_) => return INVALID_ARG,
        }
    };

    if !src_folder.exists() {
        println!(
            "-- Папка {} не найдена. Создать папку?",
            src_folder.display()
        );

        let mut buf = [0u8; 64];

        loop {
            print!("[Y/Yes или N/No] ");
            let _ = io::stdout().flush();

            let n = match io::stdin().read(&mut buf) {
                Ok(0) => return 0,
                Ok(n) => n,
                Err(_) => {
                    println!("-- Ошибка в чтении ввода!");
                    wait_for_exit();
                    return READ_ERR;
                }
            };

            let input = buf[..n].trim_ascii();

            if input.eq_ignore_ascii_case(b"y") || input.eq_ignore_ascii_case(b"yes") {
                if let Err(e) = fs::create_dir_all(src_folder) {
                    eprintln!(
                        "-- Не удалось создать папку mods менеджера в {}: {}",
                        src_folder.display(),
                        e.raw_os_error().unwrap_or(-1)
                    );
                    wait_for_exit();
                    return MOD_FOLDER_CREAT_ERR;
                }
                clear_screen();
                println!("-- Папка {} создана успешно!", src_folder.display());
                break;
            } else if input.eq_ignore_ascii_case(b"n") || input.eq_ignore_ascii_case(b"no") {
                println!("-- Папка с модами нужна для работы программы.");
                wait_for_exit();
                return 0;
            } else {
                println!("-- Неверный ввод. Пожалуйста, введите предложенные опции.");
            }
        }
    }

    let game_path = match get_game_path(APP_ID) {
        Some(path) => path,
        None => {
            println!("-- Страйв не найден по app id. Взят путь по умолчанию: {DEFAULT_PATH}.");
            PathBuf::from(DEFAULT_PATH)
        }
    };

    let paks_folder = game_path.join(r"RED\Content\Paks");
    if !paks_folder.exists() {
        println!(
            "-- Папка с архивами игры не найдена: {}",
            paks_folder.display()
        );
        wait_for_exit();
        return NO_PAKS_FOLDER;
    }
    let dest_folder = paks_folder.join("~mods");
    if let Err(e) = fs::create_dir_all(&dest_folder) {
        eprintln!(
            "-- Не удалось создать папку ~mods игры в папке {}: {}",
            paks_folder.display(),
            e.raw_os_error().unwrap_or(-1)
        );
        wait_for_exit();
        return GAME_MOD_FOLDER_CREAT_ERR;
    }

    let sig_path = paks_folder.join("pakchunk0-WindowsNoEditor.sig");
    if !sig_path.exists() {
        println!(
            "-- Отсутствует файл .sig {}. Проверьте целостность файлов игры в Steam или переустановите игру.",
            sig_path.display()
        );
        wait_for_exit();
        return NO_SIG;
    }
    if file_len(&sig_path).is_none_or(|len| len == 0) {
        println!(
            "-- Некорректный размер у файла .sig {}. Проверьте целостность файлов игры в Steam или переустановите игру.",
            sig_path.display()
        );
        wait_for_exit();
        return BAD_SIG;
    }

    let mut errors = String::new();
    let mut mod_paths = Vec::new();
    let mut actives = Vec::new();
    let mut dest_paths = Vec::new();
    let mut sig_paths = Vec::new();
    let mut input = [0u8; 512];
    let mut indices = Vec::new();

    'main_loop: loop {
        mod_paths.clear();
        actives.clear();
        dest_paths.clear();
        sig_paths.clear();
        indices.clear();

        if let Ok(entries) = fs::read_dir(src_folder) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() && is_pak(&path) {
                    mod_paths.push(path);
                }
            }
        }

        if let Ok(entries) = fs::read_dir(&dest_folder) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file()
                    && is_pak(&path)
                    && let Some(file_name) = path.file_name()
                {
                    let trans_path = src_folder.join(file_name);
                    if !mod_paths.contains(&trans_path) {
                        match fs::copy(&path, &trans_path) {
                            Ok(byte_count) => {
                                println!(
                                    "-- Из игры скопирован мод {}, которого не было в менеджере ({byte_count} байт).",
                                    file_name.display()
                                );
                                mod_paths.push(trans_path);
                            }
                            Err(e) => {
                                eprintln!(
                                    "-- Не удалось скопировать из игры мод {}, которого не было в менеджере: {}.",
                                    file_name.display(),
                                    e.raw_os_error().unwrap_or(-1)
                                );
                            }
                        }
                    }
                }
            }
        }

        if mod_paths.is_empty() {
            println!(
                "-- Нет модов ни в игре, ни в менеджере.\n  -- Папка менеджера: {}\n  -- Папка игры: {}",
                src_folder.display(),
                dest_folder.display()
            );
            wait_for_exit();
            return NO_MODS;
        }

        mod_paths.sort_by_cached_key(|p| p.file_name().unwrap_or_default().to_ascii_lowercase());

        for (i, mod_path) in mod_paths.iter().enumerate() {
            let file_name = mod_path.file_name().unwrap();
            let dest_p = dest_folder.join(file_name);
            let sig_p = dest_folder.join(mod_path.with_extension("sig").file_name().unwrap());

            let active =
                dest_p.is_file() && sig_p.is_file() && file_len(&dest_p) == file_len(mod_path);

            let status = if active {
                "\x1b[32mАктивен\x1b[0m"
            } else {
                "\x1b[90mНеактивен\x1b[0m"
            };
            println!("{}. {} --- {status}", i + 1, file_name.display());

            actives.push(active);
            dest_paths.push(dest_p);
            sig_paths.push(sig_p);
        }

        let input_type = loop {
            print!(
                "\
                -- Номер мода - активировать/деактивировать мод  |  \
                Enter - обновить\n\
                -- all - активировать всё  |  \
                none - деактивировать всё\n\
                Ввод: \
            "
            );
            io::stdout().flush().unwrap();

            let n = match io::stdin().read(&mut input) {
                Ok(0) => return 0,
                Ok(n) => n,
                Err(_) => return READ_ERR,
            };

            let trimmed = input[..n].trim_ascii();
            if trimmed.is_empty() {
                clear_screen();
                continue 'main_loop;
            }

            if trimmed.eq_ignore_ascii_case(b"all") {
                break InputType::All;
            }
            if trimmed.eq_ignore_ascii_case(b"none") {
                break InputType::None;
            }

            let Ok(text) = str::from_utf8(trimmed) else {
                clear_screen();
                println!("Нужно ввести именно номер!");
                continue 'main_loop;
            };

            let mut first = true;
            for part in text.split_whitespace() {
                match part.parse::<usize>() {
                    Ok(num) if num >= 1 && num <= mod_paths.len() => {
                        let idx = num - 1;
                        if !indices.contains(&idx) {
                            indices.push(idx);
                        }
                    }
                    Ok(_) => {
                        clear_screen();
                        println!("Нужен номер из диапазона!");
                        if first {
                            continue 'main_loop;
                        }
                    }
                    Err(_) => {
                        clear_screen();
                        println!("Нужно ввести именно номер!");
                        if first {
                            continue 'main_loop;
                        }
                    }
                }
                first = false;
            }

            break InputType::Indices;
        };

        match input_type {
            InputType::Indices => {
                for &idx in &indices {
                    if actives[idx] {
                        disable_mod(&dest_paths[idx], &sig_paths[idx], &mut errors);
                    } else {
                        enable_mod(
                            &mod_paths[idx],
                            &dest_paths[idx],
                            &sig_paths[idx],
                            &sig_path,
                            &mut errors,
                        );
                    }
                }
            }
            InputType::All => {
                for i in 0..mod_paths.len() {
                    if !actives[i] {
                        enable_mod(
                            &mod_paths[i],
                            &dest_paths[i],
                            &sig_paths[i],
                            &sig_path,
                            &mut errors,
                        );
                    }
                }
            }
            InputType::None => {
                for i in 0..mod_paths.len() {
                    if actives[i] {
                        disable_mod(&dest_paths[i], &sig_paths[i], &mut errors);
                    }
                }
            }
        }

        clear_screen();

        if !errors.is_empty() {
            eprintln!("{errors}");
            errors.clear();
        }
    }
}

fn is_pak(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pak"))
}

fn file_len(path: &Path) -> Option<u64> {
    fs::metadata(path).ok().map(|m| m.len())
}

fn clear_screen() {
    println!("\x1b[2J\x1b[1;1H");
}

fn wait_for_exit() {
    print!("Нажмите Enter для выхода...");
    io::stdout().flush().unwrap();
    let _ = io::stdin().read(&mut [0u8]);
}

fn enable_mod(
    mod_path: &Path,
    dest_path: &Path,
    sig_dest_path: &Path,
    sig_path: &Path,
    errors: &mut String,
) {
    if let Err(e) = fs::copy(mod_path, dest_path) {
        let name = mod_path.file_name().unwrap_or(mod_path.as_os_str());
        let _ = writeln!(
            errors,
            "Pak не скопировался в ~mods игры {}: {e}",
            name.display()
        );
        return;
    }
    if let Err(e) = fs::copy(sig_path, &sig_dest_path) {
        let _ = writeln!(errors, "Sig не скопировался в ~mods игры: {e}");
    }
}

fn disable_mod(dest_path: &Path, sig_dest_path: &Path, errors: &mut String) {
    if let Err(e) = fs::remove_file(dest_path) {
        let _ = writeln!(errors, "Не удалось удалить {}: {e}", dest_path.display());
    }
    if let Err(e) = fs::remove_file(sig_dest_path) {
        let _ = writeln!(
            errors,
            "Не удалось удалить {}: {e}",
            sig_dest_path.display()
        );
    }
}

fn get_game_path(app_id: &str) -> Option<PathBuf> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let steam_key = hkcu.open_subkey(r"Software\Valve\Steam").ok()?;
    let steam_path_str: String = steam_key.get_value("SteamPath").ok()?;
    let steam_path = PathBuf::from(steam_path_str);

    let mut library_paths = vec![steam_path.clone()];

    let vdf_path = steam_path.join("steamapps").join("libraryfolders.vdf");
    if let Ok(content) = fs::read_to_string(vdf_path) {
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("\"path\"")
                && let Some(raw_path) = trimmed.split('"').nth(3)
            {
                let clean_path = raw_path.replace(r"\\", r"\");
                library_paths.push(PathBuf::from(clean_path));
            }
        }
    }

    let manifest_name = format!("appmanifest_{app_id}.acf");
    for lib in library_paths {
        let steamapps = lib.join("steamapps");
        let manifest_path = steamapps.join(&manifest_name);
        if let Ok(manifest) = fs::read_to_string(manifest_path) {
            for line in manifest.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with("\"installdir\"")
                    && let Some(install_dir) = trimmed.split('"').nth(3)
                {
                    let game_dir = steamapps.join("common").join(install_dir);
                    if game_dir.exists() {
                        return Some(game_dir);
                    }
                }
            }
        }
    }

    None
}
