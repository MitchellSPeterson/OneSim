//! Borrowed-key lookup for `HashMap<Key{ name: String, meta: M }, _>`: query with a
//! `(&str, M)` tuple, no `String` allocation.
use std::hash::{Hash, Hasher};

pub(crate) trait Lookup<M> {
    fn key(&self) -> (&str, M);
}

impl<M: Copy> Lookup<M> for (&str, M) {
    fn key(&self) -> (&str, M) {
        *self
    }
}

impl<M: PartialEq> PartialEq for dyn Lookup<M> + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}

impl<M: Eq> Eq for dyn Lookup<M> + '_ {}

impl<M: Hash> Hash for dyn Lookup<M> + '_ {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let (name, meta) = self.key();
        name.hash(state);
        meta.hash(state);
    }
}

/// `impl Lookup<$meta>` + `Borrow<dyn Lookup<$meta>>` for a key struct `{ $name: String, meta }`.
macro_rules! impl_lookup {
    ($key:ty, $name:ident, $meta:ty) => {
        impl $crate::lookup::Lookup<$meta> for $key {
            fn key(&self) -> (&str, $meta) {
                (&self.$name, self.meta)
            }
        }

        impl<'a> ::std::borrow::Borrow<dyn $crate::lookup::Lookup<$meta> + 'a> for $key {
            fn borrow(&self) -> &(dyn $crate::lookup::Lookup<$meta> + 'a) {
                self
            }
        }
    };
}
pub(crate) use impl_lookup;
