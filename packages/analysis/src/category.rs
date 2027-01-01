//! The category of a run (design.md, section 4.2). The reasons are in `docs/decisions/0012-category-id.md`.

use crate::log::Header;

/// The ID is `<game>.<difficulty>.<shot type>`. In a game whose runs are also divided by something else, this follows
/// as `.mode-…`, `.route-…` and `.equipment-…`, in this order. Only lowercase letters, digits, "-" and "." are used.
///
/// **Users' data refers to the IDs, so an existing one must never change.** `None` if the category is not known.
pub fn of(header: &Header) -> Option<String> {
    let game = header.game.as_deref()?;
    let [difficulty, character, shot] = [header.difficulty, header.character, header.shot]
        .map(|n| n.and_then(|n| usize::try_from(n).ok()));
    let (difficulty, character, shot) = match game {
        "th11" => (
            ["easy", "normal", "hard", "lunatic", "extra"].get(difficulty?)?,
            ["reimu", "marisa"].get(character?)?,
            ["a", "b", "c"].get(shot?)?,
        ),
        _ => return None,
    };
    Some(format!("{game}.{difficulty}.{character}-{shot}"))
}
