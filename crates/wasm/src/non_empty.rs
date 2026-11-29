// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::iter;

use serde::{Serialize, Serializer};
use tsify::Tsify;

/// A list of at least one item, which reaches the page as one array.
#[derive(Debug, PartialEq, Eq, Tsify)]
#[tsify(type = "[T, ...T[]]")]
pub(crate) struct NonEmpty<T> {
    first: T,
    rest: Vec<T>,
}

impl<T> NonEmpty<T> {
    pub(crate) fn collect_from(items: impl IntoIterator<Item = T>) -> Option<Self> {
        let mut items = items.into_iter();
        items.next().map(|first| Self {
            first,
            rest: items.collect(),
        })
    }
}

impl<T: Serialize> Serialize for NonEmpty<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(iter::once(&self.first).chain(&self.rest))
    }
}
