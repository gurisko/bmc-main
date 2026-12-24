fn main() -> anyhow::Result<()> {
    bmc_system_overlay::run_standalone(Box::new(
        bmc_overlay_install_confirm::InstallConfirmOverlay::default(),
    ))
}
