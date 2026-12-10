/// Which Path of Exile game the data belongs to.
///
/// Mirrors AHK's `vars.poe_version` (`""` for PoE1, `" 2"` for PoE2). T08 unifies this with
/// `eui_core`'s own enum through a `From` impl.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum GameVersion {
    /// Path of Exile 1.
    #[default]
    Poe1,
    /// Path of Exile 2.
    Poe2,
}

impl GameVersion {
    /// The suffix AHK appends to file names: `""` for PoE1, `" 2"` for PoE2
    /// (e.g. `maps.json` / `maps 2.json`).
    pub fn suffix(self) -> &'static str {
        match self {
            GameVersion::Poe1 => "",
            GameVersion::Poe2 => " 2",
        }
    }

    /// `true` for PoE2 (`vars.poe_version` truthy).
    pub fn is_poe2(self) -> bool {
        self == GameVersion::Poe2
    }
}
