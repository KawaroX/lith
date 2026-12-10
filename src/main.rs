use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match lith::cli::run_args(&args) {
        Ok(output) => {
            if !output.is_empty() {
                println!("{output}");
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("错误 [{}]：{err}", err.kind_name());
            ExitCode::from(err.exit_code() as u8)
        }
    }
}
