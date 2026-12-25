// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use emmm_lib::modules::mcp::api::{
    default_app_data_dir, run_self_check, run_stdio_server, StdioServerOptions,
};
use std::path::PathBuf;

#[cfg(all(target_os = "windows", not(debug_assertions)))]
fn attach_parent_console_if_needed() {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_UNKNOWN};
    use windows_sys::Win32::System::Console::{
        AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE,
    };
    // SAFETY: standard Win32 console attach only when stdout is not already piped/redirected.
    unsafe {
        let handle = GetStdHandle(STD_OUTPUT_HANDLE);
        if handle.is_null()
            || handle == INVALID_HANDLE_VALUE
            || GetFileType(handle) == FILE_TYPE_UNKNOWN
        {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let is_stdio = args.iter().any(|a| a == "--mcp-stdio");
    let is_self_check = args.iter().any(|a| a == "--mcp-self-check");

    if is_stdio || is_self_check {
        #[cfg(all(target_os = "windows", not(debug_assertions)))]
        if is_self_check {
            attach_parent_console_if_needed();
        }
        let mut app_data_dir: Option<PathBuf> = None;
        let mut allow_mutations = false;
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            match arg.as_str() {
                "--workspace" => {
                    if let Some(value) = iter.next() {
                        app_data_dir = Some(PathBuf::from(value));
                    } else {
                        eprintln!("emmm --mcp error: missing path after --workspace");
                        std::process::exit(1);
                    }
                }
                "--allow-mutations" => {
                    allow_mutations = true;
                }
                _ => {}
            }
        }
        let options = StdioServerOptions {
            app_data_dir: app_data_dir.unwrap_or_else(default_app_data_dir),
            allow_mutations,
        };
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("create tokio runtime for MCP mode");

        let exit_code = rt.block_on(async move {
            if is_self_check {
                match run_self_check(&options).await {
                    Ok(result) => {
                        match serde_json::to_string_pretty(&result) {
                            Ok(json) => println!("{json}"),
                            Err(err) => {
                                eprintln!("emmm --mcp error: {err}");
                                return 1;
                            }
                        }
                        if result.ok {
                            0
                        } else {
                            1
                        }
                    }
                    Err(error) => {
                        eprintln!("emmm --mcp self-check failed: {error}");
                        1
                    }
                }
            } else {
                match run_stdio_server(options).await {
                    Ok(()) => 0,
                    Err(error) => {
                        eprintln!("emmm --mcp error: {error}");
                        1
                    }
                }
            }
        });
        std::process::exit(exit_code);
    }

    emmm_lib::run()
}
