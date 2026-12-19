// Copyright (C) 2026  Braiins Forge s.r.o.
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.
//
// Braiins Systems s.r.o. and Braiins Forge s.r.o. each reserve the right
// to grant any party a license to this program, or any part thereof,
// under any terms, and such a grant shall be considered distinct from
// the grant above.

//! A widget's upload while the user decides on it.

use std::time::Duration;

use tokio::sync::oneshot;

use super::Rig;
use super::uid_clash::{OTHER_UID, widget_with_uid};
use crate::packages::WidgetInstallError;
use crate::widget_package::ConfirmUpload;
use crate::widget_package::fixtures::{encode, package_tree, valid_nar};

/// A confirm that reports being asked, then answers what the test sends.
fn parked() -> (
    ConfirmUpload,
    oneshot::Receiver<()>,
    oneshot::Sender<Result<(), WidgetInstallError>>,
) {
    let (asked_tx, asked) = oneshot::channel();
    let (answer, answered) = oneshot::channel();
    let confirm: ConfirmUpload = Box::new(move |_preview| {
        Box::pin(async move {
            asked_tx
                .send(())
                .expect("BUG: the test waits for the prompt");
            answered.await.expect("BUG: the test answers the prompt")
        })
    });
    (confirm, asked, answer)
}

#[tokio::test]
async fn the_profile_is_free_while_the_user_answers() {
    let rig = Rig::new();
    let (confirm, asked, answer) = parked();
    let user = async {
        asked.await.expect("BUG: the upload is put to the user");
        let lock = bmc_nix::profile::lock_profile_with_timeout(
            &rig.profile_dir,
            Duration::from_millis(10),
        )
        .await
        .expect("BUG: the profile lock file opens");
        let free = lock.is_some();
        drop(lock);
        answer.send(Ok(())).expect("BUG: the install waits");
        free
    };

    let (_, free) = tokio::join!(
        rig.install_with(valid_nar("example", "1.2.3"), Some(confirm)),
        user
    );

    assert!(
        free,
        "a prompt nobody answers must not hold off upgrades and other installs"
    );
}

#[tokio::test]
async fn an_install_while_the_user_answers_leaves_the_asked_upload_staged() {
    let rig = Rig::new();
    let (confirm, asked, answer) = parked();
    let other_writer = async {
        asked.await.expect("BUG: the upload is put to the user");
        let other = rig
            .install(encode(&package_tree(
                "clock",
                widget_with_uid("clock", "1.0.0", OTHER_UID),
            )))
            .await;
        answer.send(Ok(())).expect("BUG: the install waits");
        other
    };

    let (installed, other) = tokio::join!(
        rig.install_with(valid_nar("example", "1.2.3"), Some(confirm)),
        other_writer
    );

    other.expect("BUG: the other writer's widget installs");
    assert!(
        installed.is_ok(),
        "the other install's sweep must spare a staged upload: {installed:?}"
    );
}
