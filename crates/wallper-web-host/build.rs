#[path = "../winres_helper.rs"]
mod winres_helper;

fn main() {
    winres_helper::embed_windows_resources("wallper-web-host", "Wallper Interactive Web Scene Host");
}
