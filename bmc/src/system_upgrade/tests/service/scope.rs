use super::*;

#[tokio::test]
async fn widget_update_while_upgrade_running_is_busy() {
    let (service, _timezone) = stub_service().await;
    let _upgrade = service
        .run_gate
        .try_lock()
        .expect("BUG: nothing holds the gate yet");

    let result = service
        .check_for_upgrade(Vec::new(), UpgradeScope::Widgets { only: Vec::new() })
        .await;

    assert!(
        matches!(result, Err(SystemUpgradeError::UpgradeInProgress)),
        "got {result:?}"
    );
}
