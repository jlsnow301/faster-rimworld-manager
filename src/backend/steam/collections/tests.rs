use super::*;

fn response<T: DeserializeOwned>(json: &str) -> T {
    serde_json::from_str::<Envelope<T>>(json).unwrap().response
}

#[test]
fn merges_explicit_roots_in_member_order_without_following_cycles() {
    let root = 3521297585;
    let linked = 3521319712;
    let members = root_members(
        root,
        response(
            r#"{"response":{"collectiondetails":[
        {"publishedfileid":"3521297585","result":1,"children":[
            {"publishedfileid":"3578462306","sortorder":1,"filetype":0},
            {"publishedfileid":"3794747458","sortorder":0,"filetype":0},
            {"publishedfileid":"3521319712","sortorder":571,"filetype":2},
            {"publishedfileid":"3794747458","sortorder":700,"filetype":0}
        ]}]}}"#,
        ),
    )
    .unwrap();
    let detail_json = r#"{"response":{"publishedfiledetails":[
        {"publishedfileid":"3578462306","result":1,"consumer_app_id":294100,"visibility":0,"banned":0,"title":"Consistent Text"},
        {"publishedfileid":"3521319712","result":1,"consumer_app_id":294100,"visibility":0,"banned":0,"title":"The Progression Content"},
        {"publishedfileid":"3794747458","result":1,"consumer_app_id":294100,"visibility":0,"banned":0,"title":"Localizer"},
        {"publishedfileid":"3521297585","result":1,"consumer_app_id":294100,"visibility":0,"banned":0,"title":"The Progression Modpack [UPDATED 1.7]"}
    ]}}"#;
    let a = assemble(
        root,
        members,
        checked_details(
            &[root, linked, 3794747458, 3578462306],
            response(detail_json),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(a.title(), "The Progression Modpack [UPDATED 1.7]");
    assert_eq!(
        (a.linked()[0].id(), a.linked()[0].title()),
        (linked, Some("The Progression Content"))
    );
    assert_eq!(
        merge([&a])
            .iter()
            .map(CollectionItem::id)
            .collect::<Vec<_>>(),
        [3794747458, 3578462306]
    );
    let b = assemble(linked, vec![(root, true), (3578462306, false), (1, false)], {
        let mut details = checked_details(&[root, linked, 3794747458, 3578462306], response(detail_json)).unwrap();
        details.extend(checked_details(&[1], response(r#"{"response":{"publishedfiledetails":[{"publishedfileid":"1","result":9}]}}"#)).unwrap());
        details
    }).unwrap();
    assert_eq!(b.linked()[0].id(), root);
    let joined = merge([&a, &b, &a]);
    assert_eq!(
        joined.iter().map(CollectionItem::id).collect::<Vec<_>>(),
        [3794747458, 3578462306, 1]
    );
    assert_eq!(joined[1].sources(), [root, linked]);
    assert_eq!(
        joined[2].details(),
        &ItemDetails::Unavailable("Steam result 9".into())
    );
}

#[test]
fn distinguishes_unavailable_members_and_roots_from_empty_collections() {
    let empty = r#"{"response":{"collectiondetails":[{"publishedfileid":"3521297585","result":1,"children":[]}]}}"#;
    let failed = r#"{"response":{"collectiondetails":[{"publishedfileid":"1","result":9,"children":null}]}}"#;
    assert!(
        root_members(3521297585, response(empty))
            .unwrap()
            .is_empty()
    );
    assert!(root_members(1, response(failed)).is_err());
    assert!(root_members(123, response(empty)).is_err());
    let details = r#"{"response":{"publishedfiledetails":[
        {"publishedfileid":"21","result":1,"consumer_app_id":440,"visibility":0,"banned":0},
        {"publishedfileid":"22","result":1,"consumer_app_id":294100,"visibility":2,"banned":0},
        {"publishedfileid":"23","result":9},
        {"publishedfileid":"3521297585","result":1,"consumer_app_id":294100,"visibility":0,"banned":0}
    ]}}"#;
    assert!(checked_details(&[21, 22, 23, 24], response(details)).is_err());
    assert!(checked_details(&[21, 22, 23, 24, 3521297585], response(details)).is_err());
    let files = checked_details(&[3521297585, 21, 22, 23], response(details)).unwrap();
    let resolved = assemble(
        3521297585,
        vec![(21, false), (22, false), (23, false)],
        files,
    )
    .unwrap();
    assert_eq!(
        merge([&resolved])
            .iter()
            .map(CollectionItem::details)
            .collect::<Vec<_>>(),
        [
            &ItemDetails::Unavailable("Not a RimWorld Workshop item".into()),
            &ItemDetails::Unavailable("Not publicly accessible".into()),
            &ItemDetails::Unavailable("Steam result 9".into()),
        ]
    );
    let files = checked_details(&[3521297585, 21, 22, 23], response(details)).unwrap();
    assert!(assemble(21, Vec::new(), files).is_err());
}

#[test]
fn accepts_only_positive_ids_and_steam_community_detail_links() {
    assert_eq!(parse_id(" 03521297585 "), Some(3521297585));
    assert_eq!(
        parse_id("https://steamcommunity.com/workshop/filedetails/?id=3521297585&l=english"),
        Some(3521297585)
    );
    assert_eq!(
        parse_id("https://steamcommunity.com/sharedfiles/filedetails?id=3521297585"),
        Some(3521297585)
    );
    for input in [
        "0",
        "-2",
        "+2",
        "https://steamcommunity.com.attacker.invalid/workshop/filedetails?id=1",
        "https://steamcommunity.com/workshop/filedetails?id=1&id=2",
    ] {
        assert_eq!(parse_id(input), None);
    }
}
