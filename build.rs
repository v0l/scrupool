use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=web/dist");
    let dist = Path::new("web/dist");
    if !dist.join("index.html").exists() {
        std::fs::create_dir_all(dist).expect("create web/dist");
        std::fs::write(
            dist.join("index.html"),
            "<!doctype html><html><body><div id=\"app\">dashboard not built, run bun run build in web/</div></body></html>",
        )
        .expect("write stub index.html");
    }
}
