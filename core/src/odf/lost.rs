// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a refused save would have lost, in a person's words. **\[GENERIC\]** The drawings, controls
//! and embedded objects any document can hold are named here; what is in a body is the document
//! type's to name.

use crate::tr;

/// What `losses` of [`super::envelope::losses`] are, each thing once and without a count: one text
/// box is several elements and a dozen attributes. `named` says what an element of the document
/// type is, and is asked first, with the attribute if only that is lost. A thing nobody names is
/// given as the file spells it.
#[must_use]
pub fn losses_in_words(
    losses: &[String],
    named: &dyn Fn(&str, Option<&str>) -> Option<&'static str>,
) -> Vec<String> {
    let mut things: Vec<&str> = Vec::new();
    let mut looks: Vec<&str> = Vec::new();
    let mut spelled: Vec<&str> = Vec::new();
    for loss in losses {
        let key = match loss.split_once(" × ") {
            Some((count, key)) if count.bytes().all(|b| b.is_ascii_digit()) => key,
            _ => loss,
        };
        let (element, attribute) = match key.split_once('@') {
            Some((element, attribute)) => (element, Some(attribute)),
            None => (key, None),
        };
        let (thing, list) = match named(element, attribute).or_else(|| drawn(element)) {
            Some(thing) if attribute.is_none() => (thing, &mut things),
            Some(thing) => (thing, &mut looks),
            None => (element, &mut spelled),
        };
        if !list.contains(&thing) {
            list.push(thing);
        }
    }
    // An attribute says something new only where its element stays.
    if things.is_empty() {
        things = looks;
    }
    let mut out: Vec<String> = things.into_iter().map(str::to_owned).collect();
    if !spelled.is_empty() {
        let names = spelled.join(", ");
        out.push(tr!("what the file calls {names}", names = names));
    }
    out
}

/// What any document can have drawn or embedded in it.
fn drawn(element: &str) -> Option<&'static str> {
    // A formula's elements are often in a namespace of their own, with no prefix.
    if element.starts_with("math:") || element.contains("/Math/MathML}") {
        return Some(tr!("formulas set as pictures"));
    }
    if element.starts_with("form:") {
        return Some(tr!("buttons and form fields"));
    }
    Some(match element {
        "draw:text-box" => tr!("text boxes"),
        "draw:custom-shape"
        | "draw:enhanced-geometry"
        | "draw:equation"
        | "draw:handle"
        | "draw:rect"
        | "draw:line"
        | "draw:polyline"
        | "draw:polygon"
        | "draw:regular-polygon"
        | "draw:path"
        | "draw:circle"
        | "draw:ellipse"
        | "draw:connector"
        | "draw:caption"
        | "draw:measure"
        | "draw:g"
        | "draw:glue-point" => tr!("drawn shapes"),
        "draw:control" => tr!("buttons and form fields"),
        "draw:object"
        | "draw:object-ole"
        | "draw:plugin"
        | "draw:applet"
        | "draw:floating-frame" => tr!("embedded objects"),
        "draw:a"
        | "draw:image-map"
        | "draw:area-rectangle"
        | "draw:area-circle"
        | "draw:area-polygon" => tr!("links on pictures"),
        "svg:title" | "svg:desc" => tr!("descriptions of pictures"),
        "office:event-listeners" | "script:event-listener" => tr!("macros"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::losses_in_words;

    fn words(losses: &[&str]) -> Vec<String> {
        let losses: Vec<String> = losses.iter().map(|&loss| loss.to_owned()).collect();
        losses_in_words(&losses, &|element, attribute| match (element, attribute) {
            ("x:mark", _) => Some("marks"),
            ("x:frame", Some(_)) => Some("the place of a picture"),
            _ => None,
        })
    }

    #[test]
    fn a_thing_is_named_once_however_much_of_it_goes() {
        assert_eq!(
            words(&[
                "2 × draw:text-box",
                "2 × x:frame@svg:x",
                "draw:text-box@fo:min-height",
                "x:mark",
                "x:mark@x:name",
            ]),
            ["text boxes", "marks"]
        );
    }

    #[test]
    fn an_attribute_counts_where_its_element_stays() {
        assert_eq!(
            words(&["x:frame@svg:x", "3 × x:frame@svg:y"]),
            ["the place of a picture"]
        );
    }

    #[test]
    fn what_nobody_names_is_spelled_as_the_file_has_it() {
        assert_eq!(
            words(&["12 × x:odd", "x:odd@x:a", "x:other@x:a", "form:button"]),
            [
                "buttons and form fields",
                "what the file calls x:odd, x:other"
            ]
        );
        assert_eq!(
            words(&["{http://www.w3.org/1998/Math/MathML}mrow"]),
            ["formulas set as pictures"]
        );
    }
}
