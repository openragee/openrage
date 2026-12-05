//! Windows launcher: starts the host engine (`victory.exe` or `--engine <exe>`) suspended,
//! injects `or_loader.dll` before the first instruction executes, and forwards its exit code.

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Memory::{VirtualAllocEx, MEM_COMMIT, PAGE_READWRITE};
use windows_sys::Win32::System::Threading::{
    CreateProcessW, CreateRemoteThread, GetExitCodeProcess, ResumeThread, WaitForSingleObject,
    CREATE_SUSPENDED, INFINITE, PROCESS_INFORMATION, STARTUPINFOW,
};

pub(crate) fn main() {
    let mut args = std::env::args_os();
    let _ = args.next();
    let mut game_dir: Option<PathBuf> = None;
    let mut engine_override: Option<PathBuf> = None;
    let mut rest: Vec<String> = Vec::new();
    while let Some(arg) = args.next() {
        if arg == "--game" {
            game_dir = args.next().map(PathBuf::from);
        } else if arg == "--engine" {
            engine_override = args.next().map(PathBuf::from);
        } else {
            rest.push(arg.to_string_lossy().into_owned());
        }
    }
    let code = run(game_dir.as_deref(), engine_override.as_deref(), &rest);
    std::process::exit(code as i32);
}

/// Start `engine_override` (or `victory.exe` beside this executable) with `or_loader.dll` injected.
fn run(game_dir: Option<&Path>, engine_override: Option<&Path>, args: &[String]) -> u32 {
    let Some(own) = std::env::current_exe().ok() else {
        return 2;
    };
    let Some(folder) = own.parent().map(Path::to_path_buf) else {
        return 2;
    };
    let engine = engine_override
        .map(Path::to_path_buf)
        .unwrap_or_else(|| folder.join("victory.exe"));
    let dll = folder.join("or_loader.dll");
    if !engine.is_file() {
        eprintln!(
            "openrage-loader: host executable not found at {}",
            engine.display()
        );
        return 2;
    }
    if !dll.is_file() {
        eprintln!(
            "openrage-loader: or_loader.dll must sit beside openrage-loader.exe in {}",
            folder.display()
        );
        return 2;
    }

    if let Some(dir) = game_dir {
        std::env::set_var("OPENRAGE_GAME_DIR", dir);
        std::env::set_var("VICTORY_GAME_DIR", dir);
    }

    let mut line = format!("\"{}\"", engine.display());
    for arg in args {
        line.push(' ');
        if arg.contains([' ', '\t']) && !(arg.starts_with('"') && arg.ends_with('"')) {
            line.push('"');
            line.push_str(arg);
            line.push('"');
        } else {
            line.push_str(arg);
        }
    }
    let mut wide: Vec<u16> = line.encode_utf16().chain([0]).collect();

    // SAFETY: all-zero is a valid STARTUPINFOW (null pointers, zero sizes and flags).
    let mut startup: STARTUPINFOW = unsafe { std::mem::zeroed() };
    startup.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
    // SAFETY: all-zero is a valid PROCESS_INFORMATION (null handles, zero ids).
    let mut info: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    let dir = game_dir.map(to_wide);
    // SAFETY: the name, command line and directory are NUL-terminated wide buffers alive for the
    // call (the name's temporary lives to the end of the statement), and the command line is a
    // writable owned Vec.
    let created = unsafe {
        CreateProcessW(
            to_wide(&engine).as_ptr(),
            wide.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
            CREATE_SUSPENDED,
            std::ptr::null(),
            dir.as_ref()
                .map(|wide| wide.as_ptr())
                .unwrap_or(std::ptr::null()),
            &startup,
            &mut info,
        )
    };
    if created == 0 {
        eprintln!("openrage-loader: the engine did not start");
        return 2;
    }

    // SAFETY: hProcess is the full-access handle of the suspended process just created (created !=
    // 0).
    if !unsafe { inject(info.hProcess, &dll) } {
        eprintln!("openrage-loader: the hook DLL did not go in; the engine runs without it");
    }
    // SAFETY: both handles come from the CreateProcessW call above, are closed once here and are
    // not used after.
    unsafe {
        ResumeThread(info.hThread);
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 0u32;
        GetExitCodeProcess(info.hProcess, &mut code);
        CloseHandle(info.hThread);
        CloseHandle(info.hProcess);
        code
    }
}

fn to_wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// # Safety
///
/// `process` must be a live process handle with VM_OPERATION, VM_WRITE and CREATE_THREAD rights.
unsafe fn inject(process: *mut core::ffi::c_void, dll: &Path) -> bool {
    let wide = to_wide(dll);
    let bytes = wide.len() * 2;
    let remote =
        // SAFETY: process meets inject's contract, and the call reads none of this process's
        // memory.
        unsafe { VirtualAllocEx(process, std::ptr::null(), bytes, MEM_COMMIT, PAGE_READWRITE) };
    if remote.is_null() {
        return false;
    }
    let mut written = 0usize;
    // SAFETY: the source is wide, alive and exactly bytes long, and remote is a non-null allocation
    // of bytes in process.
    let put = unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory(
            process,
            remote,
            wide.as_ptr().cast(),
            bytes,
            &mut written,
        )
    };
    if put == 0 {
        return false;
    }
    let kernel = "kernel32.dll\0".encode_utf16().collect::<Vec<_>>();
    let load = c"LoadLibraryW".as_ptr().cast();
    // SAFETY: kernel is a NUL-terminated wide name alive for the call.
    let module = unsafe { GetModuleHandleW(kernel.as_ptr()) };
    // SAFETY: load is a NUL-terminated C string literal.
    let address = unsafe { GetProcAddress(module, load) };
    let Some(address) = address else {
        return false;
    };
    let load_library: unsafe extern "system" fn(*mut core::ffi::c_void) -> u32 =
        // SAFETY: LoadLibraryW takes one pointer and returns in the same register, so it serves as
        // a thread start routine whose exit code is never read; the pointer is never called in this
        // process.
        unsafe { std::mem::transmute(address) };
    // SAFETY: kernel32 maps at the same base in every same-architecture process, so address is
    // LoadLibraryW there too, and remote holds the NUL-terminated path.
    let thread = unsafe {
        CreateRemoteThread(
            process,
            std::ptr::null(),
            0,
            Some(load_library),
            remote,
            0,
            std::ptr::null_mut(),
        )
    };
    if thread.is_null() {
        return false;
    }
    // SAFETY: thread was checked non-null above and is closed once here.
    unsafe {
        WaitForSingleObject(thread, INFINITE);
        CloseHandle(thread);
    }
    true
}
