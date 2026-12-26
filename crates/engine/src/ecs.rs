//! A small entity component system, made for state that is saved, sent and simulated again.
//!
//! Every kind of component has its own `Store`, sorted by entity. That makes the whole state easy
//! to clone, compare and serialise, and gives everything the same order on every machine. The price
//! is speed with very many entities, where archetypes (like in hecs or Bevy) would be faster.

use std::{collections::BTreeMap, fmt::Debug};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// Only a number. What it is depends on the components stored under it. Never reused.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct Entity(pub u32);

/// Data that belongs to an entity. `patch!` implements this for types that are small enough to be
/// sent whole when anything in them changes.
pub trait Component: Clone + PartialEq + Serialize + DeserializeOwned {
    /// What to send when only part of it changed.
    type Patch: Clone + Debug + PartialEq + Serialize + DeserializeOwned;

    /// What changed since `old`, if anything.
    fn diff(&self, old: &Self) -> Option<Self::Patch>;
    fn apply(&mut self, patch: Self::Patch);
}

/// Makes types components that are always sent whole.
#[macro_export]
macro_rules! whole_components {
    ($($type:ty),* $(,)?) => {$(
        impl $crate::Component for $type {
            type Patch = Self;

            fn diff(&self, old: &Self) -> Option<Self> {
                (self != old).then(|| self.clone())
            }

            fn apply(&mut self, patch: Self) {
                *self = patch;
            }
        }
    )*};
}

/// All components of one kind.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Store<T>(BTreeMap<Entity, T>);

impl<T> Default for Store<T> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<T> Store<T> {
    pub fn get(&self, entity: Entity) -> Option<&T> {
        self.0.get(&entity)
    }

    pub fn get_mut(&mut self, entity: Entity) -> Option<&mut T> {
        self.0.get_mut(&entity)
    }

    pub fn has(&self, entity: Entity) -> bool {
        self.0.contains_key(&entity)
    }

    pub fn insert(&mut self, entity: Entity, component: T) -> Option<T> {
        self.0.insert(entity, component)
    }

    pub fn remove(&mut self, entity: Entity) -> Option<T> {
        self.0.remove(&entity)
    }

    pub fn iter(&self) -> Iter<'_, T> {
        Iter(self.0.iter())
    }

    pub fn iter_mut(&mut self) -> IterMut<'_, T> {
        IterMut(self.0.iter_mut())
    }

    pub fn entities(&self) -> impl Iterator<Item = Entity> + '_ {
        self.0.keys().copied()
    }

    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.0.values()
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.0.values_mut()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// For entities that are known to have the component.
impl<T> std::ops::Index<Entity> for Store<T> {
    type Output = T;

    fn index(&self, entity: Entity) -> &T {
        &self.0[&entity]
    }
}

impl<T> std::ops::IndexMut<Entity> for Store<T> {
    fn index_mut(&mut self, entity: Entity) -> &mut T {
        self.0.get_mut(&entity).expect("entity has this component")
    }
}

pub struct Iter<'a, T>(std::collections::btree_map::Iter<'a, Entity, T>);
pub struct IterMut<'a, T>(std::collections::btree_map::IterMut<'a, Entity, T>);

impl<'a, T> Iterator for Iter<'a, T> {
    type Item = (Entity, &'a T);

    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(|(entity, component)| (*entity, component))
    }
}

impl<'a, T> Iterator for IterMut<'a, T> {
    type Item = (Entity, &'a mut T);

    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(|(entity, component)| (*entity, component))
    }
}

impl<'a, T> IntoIterator for &'a Store<T> {
    type Item = (Entity, &'a T);
    type IntoIter = Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a, T> IntoIterator for &'a mut Store<T> {
    type Item = (Entity, &'a mut T);
    type IntoIter = IterMut<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

/// Goes through the entities that are in several stores:
/// `for (entity, (place, health)) in (&mut world.places, &world.health).join()`.
pub trait Join {
    type Item;

    fn join(self) -> impl Iterator<Item = (Entity, Self::Item)>;
}

/// Both must be sorted by entity.
fn merge<A, B>(
    a: impl Iterator<Item = (Entity, A)>,
    b: impl Iterator<Item = (Entity, B)>,
) -> impl Iterator<Item = (Entity, (A, B))> {
    let mut b = b.peekable();
    a.filter_map(move |(entity, first)| {
        while b.next_if(|(other, _)| *other < entity).is_some() {}
        let (_, second) = b.next_if(|(other, _)| *other == entity)?;
        Some((entity, (first, second)))
    })
}

impl<A, B, TA, TB> Join for (A, B)
where
    A: IntoIterator<Item = (Entity, TA)>,
    B: IntoIterator<Item = (Entity, TB)>,
{
    type Item = (TA, TB);

    fn join(self) -> impl Iterator<Item = (Entity, Self::Item)> {
        merge(self.0.into_iter(), self.1.into_iter())
    }
}

impl<A, B, C, TA, TB, TC> Join for (A, B, C)
where
    A: IntoIterator<Item = (Entity, TA)>,
    B: IntoIterator<Item = (Entity, TB)>,
    C: IntoIterator<Item = (Entity, TC)>,
{
    type Item = (TA, TB, TC);

    fn join(self) -> impl Iterator<Item = (Entity, Self::Item)> {
        merge((self.0, self.1).join(), self.2.into_iter()).map(|(e, ((a, b), c))| (e, (a, b, c)))
    }
}

/// How one store changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StorePatch<T, P> {
    added: Vec<(Entity, T)>,
    changed: Vec<(Entity, P)>,
    removed: Vec<Entity>,
}

impl<T: Component> Store<T> {
    pub fn diff(&self, old: &Self) -> StorePatch<T, T::Patch> {
        let mut patch = StorePatch { added: Vec::new(), changed: Vec::new(), removed: Vec::new() };
        for (entity, component) in self {
            match old.get(entity) {
                None => patch.added.push((entity, component.clone())),
                Some(old) => patch.changed.extend(component.diff(old).map(|p| (entity, p))),
            }
        }
        patch.removed.extend(old.entities().filter(|entity| !self.has(*entity)));
        patch
    }

    pub fn apply(&mut self, patch: StorePatch<T, T::Patch>) {
        for entity in patch.removed {
            self.remove(entity);
        }
        for (entity, component) in patch.added {
            self.insert(entity, component);
        }
        for (entity, change) in patch.changed {
            if let Some(component) = self.get_mut(entity) {
                component.apply(change);
            }
        }
    }
}

/// Lets a set of stores find the one for a type, so that `world.insert(entity, component)` works.
pub trait Has<T> {
    fn store(&self) -> &Store<T>;
    fn store_mut(&mut self) -> &mut Store<T>;
}

/// Declares which components a game has. Makes a struct with a `Store` for each, and one that says
/// how it changed:
///
/// ```
/// use serde::{Deserialize, Serialize};
///
/// #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
/// pub struct Health(f32);
/// engine::whole_components!(Health);
///
/// engine::components! {
///     pub struct Entities, EntitiesPatch {
///         healths: Health,
///     }
/// }
///
/// let mut entities = Entities::default();
/// let rock = entities.spawn();
/// entities.insert(rock, Health(3.0));
/// assert_eq!(entities.healths[rock], Health(3.0));
/// ```
#[macro_export]
macro_rules! components {
    ($(#[$meta:meta])* pub struct $name:ident, $patch:ident {
        $($(#[$field_meta:meta])* $field:ident: $type:ty),* $(,)?
    }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, Default, PartialEq, ::serde::Serialize, ::serde::Deserialize)]
        pub struct $name {
            next_entity: u32,
            $($(#[$field_meta])* pub $field: $crate::Store<$type>,)*
        }

        /// How the entities changed between two moments.
        #[derive(Clone, Debug, PartialEq, ::serde::Serialize, ::serde::Deserialize)]
        pub struct $patch {
            next_entity: u32,
            $($field: $crate::StorePatch<$type, <$type as $crate::Component>::Patch>,)*
        }

        impl $name {
            /// A new entity, without any components.
            pub fn spawn(&mut self) -> $crate::Entity {
                let entity = $crate::Entity(self.next_entity);
                self.next_entity += 1;
                entity
            }

            /// Removes all components of an entity.
            pub fn despawn(&mut self, entity: $crate::Entity) {
                $(self.$field.remove(entity);)*
            }

            pub fn insert<T>(&mut self, entity: $crate::Entity, component: T)
            where
                Self: $crate::Has<T>,
            {
                $crate::Has::<T>::store_mut(self).insert(entity, component);
            }

            pub fn diff(&self, old: &Self) -> $patch {
                $patch {
                    next_entity: self.next_entity,
                    $($field: self.$field.diff(&old.$field),)*
                }
            }

            pub fn apply(&mut self, patch: $patch) {
                self.next_entity = patch.next_entity;
                $(self.$field.apply(patch.$field);)*
            }
        }

        $(impl $crate::Has<$type> for $name {
            fn store(&self) -> &$crate::Store<$type> {
                &self.$field
            }

            fn store_mut(&mut self) -> &mut $crate::Store<$type> {
                &mut self.$field
            }
        })*
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct Pos(f32);
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct Speed(f32);
    /// Only ever grows, so only what is new has to be sent.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct Log(Vec<u32>);

    crate::whole_components!(Pos, Speed);

    impl Component for Log {
        type Patch = Vec<u32>;

        fn diff(&self, old: &Self) -> Option<Vec<u32>> {
            (self != old).then(|| self.0[old.0.len()..].to_vec())
        }

        fn apply(&mut self, patch: Vec<u32>) {
            self.0.extend(patch);
        }
    }

    crate::components! {
        pub struct Things, ThingsPatch {
            positions: Pos,
            speeds: Speed,
            logs: Log,
        }
    }

    fn some_things() -> (Things, [Entity; 3]) {
        let mut things = Things::default();
        let ids = [(); 3].map(|()| things.spawn());
        for (i, id) in ids.into_iter().enumerate() {
            things.insert(id, Pos(i as f32));
        }
        things.insert(ids[0], Speed(5.0));
        things.insert(ids[2], Speed(7.0));
        things.insert(ids[1], Log(vec![1, 2]));
        (things, ids)
    }

    #[test]
    fn join_finds_entities_with_all_components() {
        let (mut things, ids) = some_things();
        for (_, (pos, speed)) in (&mut things.positions, &things.speeds).join() {
            pos.0 += speed.0;
        }
        assert_eq!(ids.map(|id| things.positions[id].0), [5.0, 1.0, 9.0]);
        assert_eq!((&things.positions, &things.speeds, &things.logs).join().count(), 0);
    }

    #[test]
    fn patches_turn_the_old_state_into_the_new_one() {
        let (old, ids) = some_things();
        let mut new = old.clone();
        new.despawn(ids[0]);
        new.positions[ids[1]].0 = 40.0;
        new.logs[ids[1]].0.push(3);
        new.speeds.remove(ids[2]);
        let extra = new.spawn();
        new.insert(extra, Pos(9.0));

        let patch = new.diff(&old);
        assert_eq!(patch.logs.changed, [(ids[1], vec![3])]);
        assert_eq!(patch.positions.changed.len(), 1, "unchanged ones are not sent");
        let bytes = postcard::to_stdvec(&patch).unwrap();
        let mut patched = old.clone();
        patched.apply(postcard::from_bytes(&bytes).unwrap());
        assert_eq!(patched, new);
    }

    #[test]
    fn entities_are_never_reused_and_survive_saving() {
        let (mut things, ids) = some_things();
        things.despawn(ids[2]);
        let json = serde_json::to_string(&things).unwrap();
        let mut loaded: Things = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded, things);
        assert!(!ids.contains(&loaded.spawn()));
    }
}
