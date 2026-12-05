use std::process::ExitCode;

fn main() -> ExitCode {
    sendcast::logging::init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(rt) => rt.block_on(sendcast::cli::main(args)),
        Err(e) => {
            eprintln!(
                "{}",
                serde_json::json!({"errors": [{"code": "internal", "message": format!("cannot start: {e}")}]})
            );
            ExitCode::from(1)
        }
    }
}
