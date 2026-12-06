fn main() {
    if std::env::var_os("CARGO_FEATURE_STEAM_CLIENT").is_some()
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux")
    {
        println!("cargo:rustc-link-arg-bin=rimworld-workshop-steam=-Wl,-rpath,$ORIGIN");
    }
}
