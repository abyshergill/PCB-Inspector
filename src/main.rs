fn main() -> eframe::Result<()> {
    if std::env::args().any(|a| a == "--about" || a == "--version" || a == "-V") {
        println!("{}", pcb_inspector::about::text());
        return Ok(());
    }
    pcb_inspector::app::run()
}
