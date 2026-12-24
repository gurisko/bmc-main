use super::fixture;
use crate::scene;
use crate::widget::install_confirm::Requester;
use bmc_widget_manifest::ParamValue;

#[tokio::test(start_paused = true)]
async fn a_placed_widget_shows_on_a_fullscreen_scene_with_its_defaults() {
    let (_temp, fixture) = fixture().await;

    let scene_id = fixture
        .scenes
        .place_installed_widget(fixture.widget_uid)
        .await
        .expect("BUG: the stamp widget fits the fullscreen viewport");

    let config = fixture.config.read().await;
    let scene = &config.scenes()[&scene_id];
    let tile = scene.widgets.values().next().expect("BUG: one tile");
    assert_eq!(
        (&scene.kind, tile.widget_type_id, tile.params.get("label")),
        (
            &scene::SceneKind::Fullscreen,
            fixture.widget_uid,
            Some(&ParamValue::String("old".into()))
        ),
    );
    drop(config);
    fixture.coordinator.shutdown_widget_manager().await;
}

#[tokio::test(start_paused = true)]
async fn a_placed_widget_instance_asks_as_its_app() {
    let (_temp, fixture) = fixture().await;
    let scene_id = fixture
        .scenes
        .place_installed_widget(fixture.widget_uid)
        .await
        .expect("BUG: the stamp widget fits the fullscreen viewport");
    let instance_id = {
        let config = fixture.config.read().await;
        config.scenes()[&scene_id]
            .widgets
            .values()
            .next()
            .expect("BUG: one tile")
            .id
            .to_string()
    };

    let requester = fixture.scenes.requester(&instance_id).await;

    assert_eq!(
        requester,
        Some(Requester {
            uid: fixture.widget_uid,
            name: "T".to_owned()
        })
    );
    fixture.coordinator.shutdown_widget_manager().await;
}

#[tokio::test(start_paused = true)]
async fn an_unknown_or_malformed_instance_has_no_requester() {
    let (_temp, fixture) = fixture().await;

    let unknown = fixture
        .scenes
        .requester(&uuid::Uuid::new_v4().to_string())
        .await;
    let malformed = fixture.scenes.requester("not-a-uuid").await;

    assert_eq!((unknown, malformed), (None, None));
    fixture.coordinator.shutdown_widget_manager().await;
}
