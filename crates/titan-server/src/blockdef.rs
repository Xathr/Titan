//! Block definitions: which properties a block has and how they map to state IDs.
//!
//! A block's states are numbered consecutively and the last property changes
//! fastest, so a state is `first + sum(value index * stride)`. That lets the
//! server pick the state for "facing east, top half" without a table of every
//! state.

/// One block with the properties that matter when it is placed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockDef {
    pub name: String,
    first: u16,
    default: u16,
    /// Property names with their values, in state-numbering order.
    props: Vec<(String, Vec<String>)>,
}

impl BlockDef {
    /// A state written out as the game writes it: `name[key=value,...]`.
    pub fn describe(&self, state: u16) -> String {
        if self.props.is_empty() {
            return self.name.clone();
        }
        let props: Vec<String> = self.props.iter().filter_map(|(key, _)| Some(format!("{key}={}", self.get(state, key)?))).collect();
        format!("{}[{}]", self.name, props.join(","))
    }

    /// Parses `block NAME FIRST DEFAULT prop=a,b,c ...` (without the leading word).
    pub(crate) fn parse<'a>(mut parts: impl Iterator<Item = &'a str>) -> Option<Self> {
        let name = parts.next()?.to_owned();
        let first = parts.next()?.parse().ok()?;
        let default = parts.next()?.parse().ok()?;
        let props = parts
            .map(|p| {
                let (key, values) = p.split_once('=')?;
                Some((key.to_owned(), values.split(',').map(str::to_owned).collect()))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self { name, first, default, props })
    }

    fn count(&self) -> u32 {
        self.props.iter().map(|(_, v)| v.len() as u32).product()
    }

    pub fn contains(&self, state: u16) -> bool {
        state >= self.first && u32::from(state - self.first) < self.count()
    }

    pub fn default_state(&self) -> u16 {
        self.default
    }

    /// The names of its properties.
    pub fn properties(&self) -> impl Iterator<Item = &str> {
        self.props.iter().map(|(name, _)| name.as_str())
    }

    pub fn has(&self, property: &str) -> bool {
        self.props.iter().any(|(k, _)| k == property)
    }

    /// The values a property can take.
    pub fn values(&self, property: &str) -> Option<&[String]> {
        self.props.iter().find(|(k, _)| k == property).map(|(_, v)| v.as_slice())
    }

    /// The value a state has for a property.
    pub fn get(&self, state: u16, property: &str) -> Option<&str> {
        let mut rest = u32::from(state.checked_sub(self.first)?);
        for (key, values) in self.props.iter().rev() {
            let len = values.len() as u32;
            if key == property {
                return values.get((rest % len) as usize).map(String::as_str);
            }
            rest /= len;
        }
        None
    }

    /// `state` with some properties changed. Unknown properties or values leave
    /// the state alone.
    pub fn with(&self, state: u16, changes: &[(&str, &str)]) -> u16 {
        let mut indices = Vec::with_capacity(self.props.len());
        let mut rest = u32::from(state.saturating_sub(self.first));
        for (_, values) in self.props.iter().rev() {
            indices.push((rest % values.len() as u32) as usize);
            rest /= values.len() as u32;
        }
        indices.reverse();
        for (key, value) in changes {
            if let Some(slot) = self.props.iter().position(|(k, _)| k == key)
                && let Some(index) = self.props[slot].1.iter().position(|v| v == value)
            {
                indices[slot] = index;
            }
        }
        let mut id = u32::from(self.first);
        let mut stride = 1;
        for (slot, (_, values)) in self.props.iter().enumerate().rev() {
            id += indices[slot] as u32 * stride;
            stride *= values.len() as u32;
        }
        id as u16
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stairs() -> BlockDef {
        BlockDef::parse(
            "oak_stairs 5463 5474 facing=north,south,west,east half=top,bottom shape=straight,inner_left,inner_right,outer_left,outer_right waterlogged=true,false"
                .split(' '),
        )
        .unwrap()
    }

    #[test]
    fn reads_and_changes_properties() {
        let s = stairs();
        assert!(s.contains(5463) && s.contains(5542) && !s.contains(5543) && !s.contains(5462));
        let d = s.default_state();
        assert_eq!(s.get(d, "facing"), Some("north"));
        assert_eq!(s.get(d, "half"), Some("bottom"));
        assert_eq!(s.get(d, "waterlogged"), Some("false"));
        let east_top = s.with(d, &[("facing", "east"), ("half", "top")]);
        assert_eq!(s.get(east_top, "facing"), Some("east"));
        assert_eq!(s.get(east_top, "half"), Some("top"));
        assert_eq!(s.get(east_top, "shape"), Some("straight"));
        assert_eq!(s.with(d, &[("facing", "nope"), ("bogus", "x")]), d);
    }
}
