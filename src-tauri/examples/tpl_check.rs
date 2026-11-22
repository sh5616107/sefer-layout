fn main() {
    let out = std::env::args().nth(1).expect("out.pdf");
    let size = std::env::args().nth(2).unwrap_or_else(|| "17x24".into());
    match typeset_ui_lib::debug_page_templates(std::path::Path::new(&out), &size) {
        Ok(n) => println!("pages: {n}"),
        Err(e) => eprintln!("error: {e}"),
    }
}
