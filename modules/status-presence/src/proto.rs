pub enum Field<'a> {
    Number(u64),
    Bytes(&'a [u8]),
    Other,
}

pub fn fields(mut proto: &[u8]) -> impl Iterator<Item = (u64, Field<'_>)> {
    std::iter::from_fn(move || {
        let key = varint(&mut proto)?;
        let field = match key & 7 {
            0 => Field::Number(varint(&mut proto)?),
            1 => {
                let (bytes, rest) = proto.split_first_chunk::<8>()?;
                proto = rest;
                Field::Number(u64::from_le_bytes(*bytes))
            }
            2 => {
                let length = usize::try_from(varint(&mut proto)?).ok()?;
                let (bytes, rest) = proto.split_at_checked(length)?;
                proto = rest;
                Field::Bytes(bytes)
            }
            5 => {
                proto = proto.get(4..)?;
                Field::Other
            }
            _ => return None,
        };
        Some((key >> 3, field))
    })
}

pub fn message(proto: &[u8], number: u64) -> Option<&[u8]> {
    fields(proto)
        .filter_map(|(at, field)| match field {
            Field::Bytes(bytes) if at == number => Some(bytes),
            _ => None,
        })
        .last()
}

fn varint(proto: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = proto.split_first()?;
        *proto = rest;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}
