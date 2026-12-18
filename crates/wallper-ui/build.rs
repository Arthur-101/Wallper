#[path = "../winres_helper.rs"]
mod winres_helper;

fn main() {
    winres_helper::embed_windows_resources("wallper-ui", "Wallper — Interactive Wallpaper Studio");
}
