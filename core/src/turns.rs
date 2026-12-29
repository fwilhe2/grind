// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

use std::pin::pin;
use std::task::{Context, Poll, Waker};

/// What `work` comes to, which waits for nothing: work that can be done in turns, done in one go.
///
/// # Panics
///
/// When `work` waits.
pub fn at_once<T>(work: impl Future<Output = T>) -> T {
    match pin!(work).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(done) => done,
        Poll::Pending => unreachable!("only a pause waits"),
    }
}
