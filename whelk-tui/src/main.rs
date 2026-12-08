fn main() -> std::process::ExitCode {
    match whelk_tui::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(sentence) => {
            eprintln!("whelk-tui: {sentence}");
            std::process::ExitCode::FAILURE
        }
    }
}
