#![doc = "Linked editing edge cases: fields, typed locals, mismatches, and non-local positions."]

use crate::json::{Json, number, object};
use crate::linked_editing::{
    FIELD, METHOD, MISMATCHED, OTHERS, TYPED, codes, expected, links, nulls, offset, retype, start,
    uri,
};
use crate::protocol::*;

#[test]
fn a_field_with_the_name_of_the_local_is_never_linked() {
    let names = [("local t", 6), ("+= t", 3), ("delocal t", 8)];
    let (mut client, uri) = start("field", FIELD);
    let linked = links(&mut client, &uri, FIELD, &names);
    nulls(
        &mut client,
        &uri,
        FIELD,
        &[("s.t", 2), ("s.t", 0), ("t: u32 }", 0), ("s: S", 0)],
    );
    let next = retype(FIELD, &linked, "tmp");
    assert!(next.contains("struct S { t: u32 }") && next.contains("s.t += tmp"));
    let next_uri = crate::linked_editing::uri("field-renamed");
    assert_eq!(codes(&mut client, &next_uri, &next), [""; 0], "{next}");
    client.close();
}

#[test]
fn typed_secret_inferred_and_struct_locals_pair_with_their_delocal() {
    let (mut client, uri) = start("typed", TYPED);
    let mut next = TYPED.to_owned();
    for (names, renamed) in [
        (
            vec![("local w", 6), ("big += w", 7), ("delocal w", 8)],
            "wide",
        ),
        (vec![("secret s:", 7), ("delocal s ", 8)], "hidden"),
        (vec![("secret ls", 7), ("delocal ls", 8)], "copy"),
        (vec![("local bare", 6), ("delocal bare", 8)], "plain"),
        (vec![("local q", 6), ("q.x", 0), ("delocal q", 8)], "point"),
    ] {
        links(&mut client, &uri, TYPED, &names);
        let linked = expected(&next, &names);
        next = retype(&next, &linked, renamed);
    }
    nulls(
        &mut client,
        &uri,
        TYPED,
        &[
            ("u64 = 0 {", 0),
            ("local secret s", 6),
            ("Point = Point", 0),
            ("Point { x: 1, y: 2 } {", 0),
            ("q.x", 2),
            ("x: 1", 0),
            ("delocal ls = sx", 13),
            ("delocal bare = out", 15),
        ],
    );
    let next_uri = crate::linked_editing::uri("typed-renamed");
    assert_eq!(codes(&mut client, &next_uri, &next), [""; 0], "{next}");
    assert!(next.contains("local point: Point") && next.contains("out += point.x"));
    client.close();
}

#[test]
fn a_delocal_that_names_another_variable_is_never_linked() {
    let mut client = Client::start();
    client.initialize();
    let uri = uri("mismatched");
    assert_eq!(codes(&mut client, &uri, MISMATCHED), ["R-WF-008"]);
    nulls(
        &mut client,
        &uri,
        MISMATCHED,
        &[("local a", 6), ("a += 1", 0), ("delocal b", 8)],
    );
    client.close();
}

#[test]
fn other_symbols_keywords_comments_and_gaps_have_no_linked_ranges() {
    let (mut client, uri) = start("others", OTHERS);
    links(
        &mut client,
        &uri,
        OTHERS,
        &[("local t", 6), ("t += g", 0), ("delocal t", 8)],
    );
    let want = expected(OTHERS, &[("local t", 6), ("t += g", 0), ("delocal t", 8)]);
    for mark in [("local t", 7), ("t += g", 1), ("delocal t", 9)] {
        assert_eq!(
            client.result(METHOD, at(&uri, OTHERS, offset(OTHERS, mark))),
            want,
            "end-of-name cursor at {mark:?}"
        );
    }
    nulls(
        &mut client,
        &uri,
        OTHERS,
        &[
            ("g: u32", 0),
            ("t += g", 5),
            ("p: &mut", 0),
            ("p += 1", 0),
            ("let v", 4),
            ("out += v", 7),
            ("for i", 4),
            ("arr[i]", 4),
            ("arr[i]", 0),
            ("fn step", 3),
            ("cant step", 5),
            ("fn main", 3),
            ("local t", 0),
            ("delocal t", 0),
            ("local t", 5),
            ("delocal t", 7),
            ("u32 = 0 {", 0),
            ("note t", 5),
            ("😀 here", 0),
            ("😀 tail", 0),
            ("😀 tail", 5),
            ("edition", 0),
        ],
    );
    client.close();
}

#[test]
fn unopened_documents_and_positions_outside_the_text_answer_null() {
    let (mut client, uri) = start("positions", OTHERS);
    let comment = OTHERS[..offset(OTHERS, ("// note", 0))]
        .matches('\n')
        .count();
    let block = OTHERS[..offset(OTHERS, ("local t", 0))]
        .matches('\n')
        .count();
    let query = |uri: &str, line: usize, character: usize| {
        let mut params = doc(uri);
        put(
            &mut params,
            "position",
            object([("line", number(line)), ("character", number(character))]),
        );
        params
    };
    for (line, character) in [
        (comment, 13),
        (comment, 400),
        (block, 47),
        (block, 400),
        (block + 2, 0),
        (9999, 0),
    ] {
        assert_eq!(
            client.result(METHOD, query(&uri, line, character)),
            Json::Null,
            "{line}:{character}"
        );
    }
    assert_eq!(
        client.result(METHOD, query(&uri, block, 8)),
        expected(OTHERS, &[("local t", 6), ("t += g", 0), ("delocal t", 8)])
    );
    assert_eq!(
        client.result(
            METHOD,
            query(&crate::linked_editing::uri("unopened"), block, 8),
        ),
        Json::Null
    );
    client.close();
}
