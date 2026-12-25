use emmm_lib::modules::mcp::api::{
    default_app_data_dir, run_self_check, run_stdio_server, StdioServerOptions,
};
use std::path::PathBuf;
use std::process::ExitCode;

fn parse_args() -> Result<(StdioServerOptions, bool), String> {
    let mut app_data_dir: Option<PathBuf> = None;
    let mut allow_mutations = false;
    let mut self_check = false;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--stdio" => {}
            "--allow-mutations" => {
                allow_mutations = true;
            }
            "--self-check" => {
                self_check = true;
            }
            "--workspace" => {
                let value = args
                    .next()
                    .ok_or_else(|| "Missing path after --workspace".to_string())?;
                app_data_dir = Some(PathBuf::from(value));
            }
            "--version" | "-V" => {
                println!("emmm-mcp {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "--help" | "-h" => {
                println!(
                    "emmm-mcp {}\n\nUsage:\n  emmm-mcp --stdio [--workspace <app_data_dir>] [--allow-mutations]\n  emmm-mcp --self-check [--workspace <app_data_dir>] [--allow-mutations]",
                    env!("CARGO_PKG_VERSION")
                );
                std::process::exit(0);
            }
            other => {
                return Err(format!("Unknown argument: {other}"));
            }
        }
    }

    let resolved_dir = app_data_dir.unwrap_or_else(default_app_data_dir);
    Ok((
        StdioServerOptions {
            app_data_dir: resolved_dir,
            allow_mutations,
        },
        self_check,
    ))
}

#[tokio::main]
async fn main() -> ExitCode {
    let (options, self_check) = match parse_args() {
        Ok(parsed) => parsed,
        Err(message) => {
            eprintln!("emmm-mcp error: {message}");
            return ExitCode::FAILURE;
        }
    };

    if self_check {
        match run_self_check(&options).await {
            Ok(result) => {
                match serde_json::to_string_pretty(&result) {
                    Ok(json) => println!("{json}"),
                    Err(err) => {
                        eprintln!("emmm-mcp error: {err}");
                        return ExitCode::FAILURE;
                    }
                }
                return if result.ok {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                };
            }
            Err(error) => {
                eprintln!("emmm-mcp self-check failed: {error}");
                return ExitCode::FAILURE;
            }
        }
    }

    if let Err(error) = run_stdio_server(options).await {
        eprintln!("emmm-mcp error: {error}");
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}
