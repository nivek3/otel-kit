fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed=proto");
    let mut config = tonic_prost_build::Config::new();
    config.protoc_executable(protoc_bin_vendored::protoc_bin_path()?);
    tonic_prost_build::configure()
        .with_extended_rust_types(true)
        .compile_with_config(
            config,
            &["proto/directory.proto".into()],
            &["proto".into(), protoc_bin_vendored::include_path()?],
        )?;
    Ok(())
}
