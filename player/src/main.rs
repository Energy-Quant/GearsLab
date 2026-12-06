mod installer;

fn main() {
    let mut args = std::env::args().skip(1);
    let result = match (args.next().as_deref(), args.next()) {
        (Some("--help"), None) => {
            println!("Usage: gearlab-player <handle|install>");
            Ok(())
        }
        (Some("--version"), None) => {
            println!("gearlab-player {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        (Some("handle"), None) => gearlab_player::handle(),
        (Some("install"), None) => installer::install().map_err(|e| e.to_string()),
        _ => Err("Usage: gearlab-player <handle|install>".to_owned()),
    };
    if let Err(e) = result {
        eprintln!("gearlab-player: {e}");
        std::process::exit(1);
    }
}
