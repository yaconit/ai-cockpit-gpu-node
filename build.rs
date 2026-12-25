fn main() {
    println!("cargo:rerun-if-changed=icons/icon.rc");
    println!("cargo:rerun-if-changed=icons/icon.ico");
    let r = embed_resource::compile("icons/icon.rc", embed_resource::NONE);
    if !matches!(r, embed_resource::CompilationResult::Ok) {
        println!("cargo:warning=图标资源未内嵌：{r}");
    }
}
