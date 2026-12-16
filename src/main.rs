fn main() -> std::process::ExitCode {
    match app_scripts::run_cli() {
        Ok(code) => std::process::ExitCode::from(code),
        Err(err) => {
            eprintln!("错误：{err:#}");
            std::process::ExitCode::FAILURE
        }
    }
}
