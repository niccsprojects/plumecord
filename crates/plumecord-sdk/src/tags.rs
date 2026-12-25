#[macro_export]
macro_rules! tags {
    (enum $name:ident { $($plain:ident,)+ ..$many:ident }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        enum $name {
            $($plain,)+
            $many(u32),
        }

        impl $name {
            const PLAIN: &[Self] = &[$(Self::$plain,)+];
            const MANY: u32 = 1 << 16;
        }

        impl From<$name> for u32 {
            fn from(tag: $name) -> Self {
                match tag {
                    $name::$many(index) => $name::MANY.saturating_add(index),
                    plain => $name::PLAIN
                        .iter()
                        .zip(0..)
                        .find_map(|(known, at)| (*known == plain).then_some(at))
                        .unwrap_or(Self::MAX),
                }
            }
        }

        impl TryFrom<u32> for $name {
            type Error = u32;

            fn try_from(tag: u32) -> Result<Self, u32> {
                if let Some(index) = tag.checked_sub(Self::MANY) {
                    return Ok(Self::$many(index));
                }
                let at = usize::try_from(tag).map_err(|_| tag)?;
                Self::PLAIN.get(at).copied().ok_or(tag)
            }
        }
    };
}
