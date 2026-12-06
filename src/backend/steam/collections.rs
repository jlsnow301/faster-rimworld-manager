pub(crate) mod comparison;
pub(crate) mod follow;

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use reqwest::{Client, Url};
use serde::{Deserialize, de::DeserializeOwned};

const COLLECTION_DETAILS: &str =
    "https://api.steampowered.com/ISteamRemoteStorage/GetCollectionDetails/v1/";
const PUBLISHED_DETAILS: &str =
    "https://api.steampowered.com/ISteamRemoteStorage/GetPublishedFileDetails/v1/";
const RIMWORLD_APP: u32 = 294100;

pub(crate) fn parse_id(input: &str) -> Option<u64> {
    let input = input.trim();
    if let Some(id) = numeric_id(input) {
        return Some(id);
    }
    let url = Url::parse(input).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !matches!(
            url.host_str(),
            Some("steamcommunity.com" | "www.steamcommunity.com")
        )
        || !matches!(
            url.path().trim_end_matches('/'),
            "/sharedfiles/filedetails" | "/workshop/filedetails"
        )
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return None;
    }
    let mut ids = url.query_pairs().filter(|(key, _)| key == "id");
    let id = numeric_id(&ids.next()?.1)?;
    ids.next().is_none().then_some(id)
}

fn numeric_id(value: &str) -> Option<u64> {
    if !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse().ok().filter(|&id| id != 0)
}

#[derive(Debug)]
pub(crate) struct Collection {
    id: u64,
    title: String,
    linked: Vec<LinkedCollection>,
    items: Vec<(u64, ItemDetails)>,
}

impl Collection {
    pub(crate) fn title(&self) -> &str {
        &self.title
    }

    pub(crate) fn linked(&self) -> &[LinkedCollection] {
        &self.linked
    }

    pub(crate) fn contains_item(&self, id: u64) -> bool {
        self.items.iter().any(|(item, _)| *item == id)
    }
}

#[derive(Debug)]
pub(crate) struct LinkedCollection {
    id: u64,
    title: Option<String>,
}

impl LinkedCollection {
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    pub(crate) fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ItemDetails {
    Available(String),
    Unavailable(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CollectionItem {
    id: u64,
    details: ItemDetails,
    sources: Vec<u64>,
}

impl CollectionItem {
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    pub(crate) fn details(&self) -> &ItemDetails {
        &self.details
    }

    pub(crate) fn sources(&self) -> &[u64] {
        &self.sources
    }
}

pub(crate) fn merge<'a>(roots: impl IntoIterator<Item = &'a Collection>) -> Vec<CollectionItem> {
    let mut indices = HashMap::new();
    let mut seen = HashSet::new();
    let mut items: Vec<CollectionItem> = Vec::new();
    for root in roots.into_iter().filter(|root| seen.insert(root.id)) {
        for (id, details) in &root.items {
            let ix = *indices.entry(*id).or_insert(items.len());
            if let Some(item) = items.get_mut(ix) {
                item.sources.push(root.id);
                if matches!(details, ItemDetails::Unavailable(_)) {
                    item.details = details.clone();
                }
            } else {
                items.push(CollectionItem {
                    id: *id,
                    details: details.clone(),
                    sources: vec![root.id],
                });
            }
        }
    }
    items
}

#[derive(Deserialize)]
struct Envelope<T> {
    response: T,
}

#[derive(Deserialize)]
struct CollectionDetails {
    collectiondetails: Vec<RootDetails>,
}

#[derive(Deserialize)]
struct RootDetails {
    publishedfileid: String,
    result: u32,
    children: Option<Vec<Child>>,
}

#[derive(Deserialize)]
struct Child {
    publishedfileid: String,
    sortorder: u32,
    filetype: u32,
}

#[derive(Deserialize)]
struct PublishedDetails {
    publishedfiledetails: Vec<PublishedFile>,
}

#[derive(Deserialize)]
struct PublishedFile {
    publishedfileid: String,
    result: u32,
    consumer_app_id: Option<u32>,
    title: Option<String>,
    visibility: Option<u32>,
    banned: Option<u32>,
}

impl PublishedFile {
    fn availability(&self) -> Result<(), String> {
        if self.result != 1 {
            return Err(format!("Steam result {}", self.result));
        }
        if self.consumer_app_id != Some(RIMWORLD_APP) {
            return Err("Not a RimWorld Workshop item".into());
        }
        if !matches!(self.visibility, Some(0 | 3)) || self.banned != Some(0) {
            return Err("Not publicly accessible".into());
        }
        Ok(())
    }
}

pub(crate) async fn fetch(id: u64) -> Result<Collection, String> {
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|error| format!("Could not initialize the Workshop client: {error}"))?;
    let roots: CollectionDetails =
        post(&client, COLLECTION_DETAILS, "collectioncount", &[id]).await?;
    let children = root_members(id, roots)?;
    let mut ids = vec![id];
    ids.extend(
        children
            .iter()
            .map(|&(child, _)| child)
            .filter(|&child| child != id),
    );
    let mut details = HashMap::with_capacity(ids.len());
    for batch in ids.chunks(100) {
        let response = post(&client, PUBLISHED_DETAILS, "itemcount", batch).await?;
        details.extend(checked_details(batch, response)?);
    }
    assemble(id, children, details)
}

async fn post<T: DeserializeOwned>(
    client: &Client,
    endpoint: &str,
    count: &str,
    ids: &[u64],
) -> Result<T, String> {
    let mut params = Vec::with_capacity(ids.len() + 1);
    params.push((count.to_owned(), ids.len().to_string()));
    params.extend(
        ids.iter()
            .enumerate()
            .map(|(ix, id)| (format!("publishedfileids[{ix}]"), id.to_string())),
    );
    client
        .post(endpoint)
        .form(&params)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| format!("Workshop request failed: {error}"))?
        .json::<Envelope<T>>()
        .await
        .map(|body| body.response)
        .map_err(|error| format!("Steam returned invalid Workshop data: {error}"))
}

fn root_members(id: u64, response: CollectionDetails) -> Result<Vec<(u64, bool)>, String> {
    let mut roots = response.collectiondetails.into_iter();
    let root = roots
        .next()
        .filter(|root| numeric_id(&root.publishedfileid) == Some(id));
    let Some(root) = root.filter(|_| roots.next().is_none()) else {
        return Err("Steam did not identify the requested collection.".into());
    };
    if root.result != 1 {
        return Err(format!(
            "Collection is inaccessible (Steam result {}).",
            root.result
        ));
    }
    let mut children = root.children.unwrap_or_default();
    children.sort_by_key(|child| child.sortorder);
    let mut seen = HashSet::new();
    let mut members = Vec::new();
    for child in children {
        let member =
            numeric_id(&child.publishedfileid).ok_or("Steam returned an invalid member ID.")?;
        if member != id && seen.insert(member) {
            members.push((member, child.filetype == 2));
        }
    }
    Ok(members)
}

fn checked_details(
    ids: &[u64],
    response: PublishedDetails,
) -> Result<HashMap<u64, PublishedFile>, String> {
    let mut details = HashMap::with_capacity(ids.len());
    for file in response.publishedfiledetails {
        let id = numeric_id(&file.publishedfileid)
            .filter(|id| ids.contains(id))
            .ok_or("Steam returned details for an unexpected Workshop ID.")?;
        if details.insert(id, file).is_some() {
            return Err("Steam returned duplicate Workshop details.".into());
        }
    }
    if details.len() != ids.len() {
        return Err("Steam returned incomplete Workshop details.".into());
    }
    Ok(details)
}

fn assemble(
    id: u64,
    children: Vec<(u64, bool)>,
    mut details: HashMap<u64, PublishedFile>,
) -> Result<Collection, String> {
    let root = details
        .remove(&id)
        .ok_or("Steam did not return collection details.")?;
    root.availability()
        .map_err(|reason| format!("Collection is inaccessible: {reason}."))?;
    let title = root.title.unwrap_or_else(|| id.to_string());
    let mut linked = Vec::new();
    let mut items = Vec::new();
    for (child, is_linked) in children {
        let file = details
            .remove(&child)
            .ok_or("Steam did not return member details.")?;
        let availability = file.availability();
        if is_linked {
            linked.push(LinkedCollection {
                id: child,
                title: availability.ok().and(file.title),
            });
        } else {
            items.push((
                child,
                match availability {
                    Ok(()) => {
                        ItemDetails::Available(file.title.unwrap_or_else(|| child.to_string()))
                    }
                    Err(reason) => ItemDetails::Unavailable(reason),
                },
            ));
        }
    }
    Ok(Collection {
        id,
        title,
        linked,
        items,
    })
}

#[cfg(test)]
mod tests;
