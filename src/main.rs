use std::io::{IsTerminal, Write};
use std::process::ExitCode;

use lith::term::{Style, Term, color_enabled, paint};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match lith::cli::run(&args) {
        Ok(out) => {
            if out.text.is_empty() {
                return ExitCode::SUCCESS;
            }
            // 默认直接输出；加了 --pager 且在终端里、内容超过一屏时交给分页器
            if out.human && out.pager && std::io::stdout().is_terminal() {
                let term = Term::detect();
                if out.text.lines().count() + 1 > term.height && lith::term::page(&out.text) {
                    return ExitCode::SUCCESS;
                }
            }
            // 输出接到 head 等提前退出的程序时，写入会遇到管道关闭，属正常情况
            let mut stdout = std::io::stdout().lock();
            let _ = writeln!(stdout, "{}", out.text).and_then(|_| stdout.flush());
            ExitCode::SUCCESS
        }
        Err(err) => {
            if std::io::stderr().is_terminal() {
                let color = color_enabled();
                eprintln!("{}{err}", paint("错误：", Style::Bad, color));
            } else {
                // 给程序读：保留错误类别，便于按类别处理
                eprintln!("错误 [{}]：{err}", err.kind_name());
            }
            ExitCode::from(err.exit_code() as u8)
        }
    }
}
