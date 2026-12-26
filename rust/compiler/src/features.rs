#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    Supported,
    Partly,
    NotYet,
}

#[derive(Debug)]
pub struct Feature {
    pub name: &'static str,
    pub status: Status,
    pub notes: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Language,
    View,
    Modifier,
    Function,
}

include!(concat!(env!("OUT_DIR"), "/features.rs"));

fn search(table: &'static [Feature], name: &str) -> Option<&'static Feature> {
    table.binary_search_by(|f| f.name.cmp(name)).ok().map(|i| &table[i])
}

pub fn all(kind: Kind) -> &'static [Feature] {
    match kind {
        Kind::Language => LANGUAGE,
        Kind::View => VIEWS,
        Kind::Modifier => MODIFIERS,
        Kind::Function => FUNCTIONS,
    }
}

pub fn find(kind: Kind, name: &str) -> Option<&'static Feature> {
    search(all(kind), name)
}

pub fn library(library: &str, function: &str) -> Option<&'static Feature> {
    search(LIBRARIES, &format!("{library}.{function}")).or_else(|| search(LIBRARIES, &format!("{library}.*")))
}

pub fn is_library(name: &str) -> bool {
    LIBRARIES.iter().any(|f| f.name.split_once('.').is_some_and(|(library, _)| library == name))
}

pub fn refusal(feature: &Feature, accepted: Status) -> Option<String> {
    if feature.status <= accepted {
        return None;
    }
    Some(format!("`{}` isn't supported yet", feature.name.trim_end_matches(".*")))
}

#[cfg(test)]
mod tests {
    use crate::{Builtin, EachOp};

    use super::*;

    #[test]
    fn tables_are_sorted_and_filled() {
        for table in [LANGUAGE, VIEWS, MODIFIERS, FUNCTIONS, LIBRARIES] {
            assert!(table.len() > 3);
            assert!(table.windows(2).all(|w| w[0].name < w[1].name));
        }
    }

    #[test]
    fn every_built_in_is_listed() {
        let aliases = ["len", "string", "tr", "sorted", "reversed", "where", "length", "colour", "hsla", "substr"];
        let names = Builtin::ALL.iter().map(|b| b.name()).filter(|n| !n.starts_with('#')).chain(aliases);
        let missing: Vec<&str> = names.filter(|n| find(Kind::Function, n).is_none()).collect();
        assert!(missing.is_empty(), "{missing:?}");
        let each = ["map", "filter", "sum", "sortBy", "any", "all", "count", "find", "first", "findIndex"];
        let each = each.into_iter().chain(["minBy", "maxBy", "reduce", "groupBy", "len"]);
        assert!(each.clone().all(|n| EachOp::named(n).is_some() && find(Kind::Function, n).is_some()));
    }

    #[test]
    fn statuses_and_messages() {
        let metal = find(Kind::View, "MetalView").unwrap();
        assert_eq!(metal.status, Status::NotYet);
        assert_eq!(refusal(metal, Status::Partly).unwrap(), "`MetalView` isn't supported yet");
        assert_eq!(refusal(metal, Status::NotYet), None);
        let scene = find(Kind::View, "Scene3D").unwrap();
        assert_eq!(scene.status, Status::Partly);
        assert_eq!(refusal(scene, Status::Partly), None);
        assert_eq!(find(Kind::Modifier, "position").unwrap().status, Status::Partly);
        assert_eq!(find(Kind::Modifier, "Segments.position").unwrap().status, Status::NotYet);
        assert_eq!(find(Kind::Modifier, "zIndex").unwrap().status, Status::NotYet);
        assert_eq!(find(Kind::Modifier, "ripple").unwrap().status, Status::NotYet);
        assert_eq!(find(Kind::Language, "slot").unwrap().status, Status::Supported);
        assert_eq!(find(Kind::Language, "shader").unwrap().status, Status::NotYet);
        assert_eq!(find(Kind::Language, "user").unwrap().status, Status::NotYet);
        assert!(find(Kind::Language, "app").is_none());
        assert_eq!(library("g3d", "pick").unwrap().status, Status::NotYet);
        assert_eq!(refusal(library("p2d", "jump").unwrap(), Status::Partly).unwrap(), "`p2d` isn't supported yet");
        assert_eq!(library("ui", "menu").map(|f| f.name), None);
        assert_eq!(library("ui", "pass").unwrap().status, Status::Supported);
        assert!(is_library("time") && is_library("ui") && !is_library("app"));
    }
}
