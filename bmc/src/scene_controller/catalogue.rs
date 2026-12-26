//! What installing and uninstalling widgets needs of the scenes.

use uuid::Uuid;

use super::{SceneController, SceneError, WidgetSettings};
use crate::compositor::WidgetInstanceKey;
use crate::config::ConfigHandle;
use crate::scene::{Scene, SceneId, SceneKind, WidgetId};
use crate::widget::WidgetInfo;
use crate::widget::install_confirm::Requester;

impl SceneController {
    /// The app behind the configured widget `instance_id`, or `None` for an unknown instance.
    pub(crate) async fn requester(&self, instance_id: &str) -> Option<Requester> {
        let widget_id: Uuid = instance_id.parse().ok()?;
        let widget_uid = self
            .config
            .read()
            .await
            .scenes()
            .values()
            .flat_map(|scene| scene.widgets.values())
            .find(|widget| widget.id.as_uuid() == widget_id)?
            .widget_type_id;
        let name = self.widget_name(&widget_uid)?;
        Some(Requester {
            uid: widget_uid,
            name,
        })
    }

    /// The uid and manifest name of the widget the package `package` installed.
    pub(crate) fn installed_widget(&self, package: &str) -> Option<(Uuid, String)> {
        let info = self.registry.installed_by_package(package)?;
        Some((info.manifest.uid, info.manifest.name))
    }

    /// The manifest name and version of the widget the package `package` installed.
    pub(crate) fn installed_widget_summary(&self, package: &str) -> Option<(String, String)> {
        let info = self.registry.installed_by_package(package)?;
        Some((info.manifest.name, info.manifest.version.to_string()))
    }

    /// How many scenes hold at least one instance of the widget `uid`.
    pub(crate) async fn scenes_with_widget(&self, uid: Uuid) -> usize {
        scenes_holding(&*self.config.read().await, uid).len()
    }

    /// What the registry knows of the widget the package `package` installed.
    pub(crate) fn installed_widget_info(&self, package: &str) -> Option<WidgetInfo> {
        self.registry.installed_by_package(package)
    }

    /// The kind of each scene holding at least one instance of the widget `uid`, in scene order.
    pub(crate) async fn kinds_of_scenes_with_widget(&self, uid: Uuid) -> Vec<SceneKind> {
        self.config
            .read()
            .await
            .scenes()
            .values()
            .filter(|scene| holds_widget(scene, uid))
            .map(|scene| scene.kind.clone())
            .collect()
    }

    /// Takes the widget `uid` off every scene and returns how many scenes that touched.
    /// A fullscreen scene of it goes, a combined one loses its instances and goes only once empty.
    pub(crate) async fn remove_widget_everywhere(&self, uid: Uuid) -> Result<usize, SceneError> {
        let affected = scenes_holding(&*self.config.read().await, uid);
        for scene_id in &affected {
            self.wait_for_preview_release(*scene_id).await;
        }

        let _edit = self.begin_edit().await?;
        let preview = self.preview.lock().await;
        let (stops, touched) = {
            let mut config = self.config.write().await;
            let affected = scenes_holding(&config, uid);
            if affected.is_empty() {
                return Ok(0);
            }
            if affected.iter().any(|id| preview.as_ref() == Some(id)) {
                return Err(SceneError::Previewed);
            }
            let (removed_scenes, removed_instances) = self
                .edit_scenes(
                    &mut config,
                    *preview,
                    |config| Ok(take_widget_off(config, &affected, uid)),
                    || SceneError::SaveFailed,
                )
                .await?;
            let mut stops = Vec::new();
            for scene in &removed_scenes {
                stops.push(self.coordinator.enqueue_scene_delete(scene).await);
            }
            for id in removed_instances {
                stops.push(
                    self.coordinator
                        .enqueue_widget_delete(WidgetInstanceKey::new(id.as_uuid()))
                        .await,
                );
            }
            (stops, affected.len())
        };
        drop(preview);

        for stop in stops {
            stop.wait().await;
        }
        self.refresh_compositor_scenes().await;
        Ok(touched)
    }

    /// Shows a just-installed widget on a fullscreen scene of its own, with its default params.
    pub(crate) async fn place_installed_widget(&self, uid: Uuid) -> Result<SceneId, SceneError> {
        self.add_fullscreen_scene(uid, WidgetSettings::default())
            .await
    }
}

fn scenes_holding(config: &ConfigHandle, uid: Uuid) -> Vec<SceneId> {
    config
        .scenes()
        .values()
        .filter(|scene| holds_widget(scene, uid))
        .map(|scene| scene.id)
        .collect()
}

fn holds_widget(scene: &Scene, uid: Uuid) -> bool {
    scene
        .widgets
        .values()
        .any(|widget| widget.widget_type_id == uid)
}

/// Takes the widget `uid` off the `affected` scenes.
/// Returns the scenes that went, and the instances taken off combined scenes that stay.
fn take_widget_off(
    config: &mut ConfigHandle,
    affected: &[SceneId],
    uid: Uuid,
) -> (Vec<Scene>, Vec<WidgetId>) {
    let mut removed_scenes = Vec::new();
    let mut removed_instances = Vec::new();
    let scenes = config.scenes_mut();
    for scene_id in affected {
        let scene = scenes
            .get_mut(scene_id)
            .expect("BUG: the scene was listed from this same locked config");
        if scene.kind == SceneKind::Combined {
            let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut scene.widgets)
                .into_iter()
                .partition(|(_, widget)| widget.widget_type_id == uid);
            scene.widgets = kept.into_iter().collect();
            removed_instances.extend(gone.into_iter().map(|(id, _)| id));
            if !scene.widgets.is_empty() {
                continue;
            }
        }
        removed_scenes.push(
            scenes
                .shift_remove(scene_id)
                .expect("BUG: the scene was just looked up"),
        );
    }
    (removed_scenes, removed_instances)
}
