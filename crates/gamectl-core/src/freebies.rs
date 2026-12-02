use std::collections::HashSet;

use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::api::{EntitlementRecord, LibraryItem};
use crate::error::{CoreError, Result};

#[derive(Debug, Clone, Default)]
pub struct OwnedCatalog {
    pub library_items: Vec<LibraryItem>,
    pub entitlements: Vec<EntitlementRecord>,
}

fn is_hex_sandbox_namespace(ns: &str) -> bool {
    ns.len() == 32 && ns.bytes().all(|b| b.is_ascii_hexdigit())
}

pub const DEFAULT_FREE_GAMES_URL: &str = "https://store-site-backend-static.ak.epicgames.com/freeGamesPromotions?locale=en-US&country=US&allowCountries=US";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FreeGameOffer {
    pub state: String,
    pub owned_status: String,
    pub title: String,
    pub window: String,
    pub slug: String,
    pub namespace: String,
    pub offer_id: String,
    pub catalog_item_ids: Vec<String>,
    pub store_url: String,
    pub checkout_url: String,
}

pub fn is_safe_offer_token(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn has_control_or_tab(s: &str) -> bool {
    s.chars().any(|c| matches!(c, '\t' | '\r' | '\n'))
}

fn first_zero_discount_offer<'a>(promo_root: Option<&'a Value>, key: &str) -> Option<&'a Value> {
    let groups = promo_root?.get(key)?.as_array()?;
    for group in groups {
        let Some(offers) = group.get("promotionalOffers").and_then(Value::as_array) else {
            continue;
        };
        for offer in offers {
            let pct = offer
                .get("discountSetting")
                .and_then(|d| d.get("discountPercentage"))
                .and_then(Value::as_i64);
            if pct == Some(0) {
                return Some(offer);
            }
        }
    }
    None
}

fn extract_page_slug(elem: &Value) -> String {
    let candidates = [
        elem.get("catalogNs")
            .and_then(|c| c.get("mappings"))
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(|m| m.get("pageSlug"))
            .and_then(Value::as_str),
        elem.get("offerMappings")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(|m| m.get("pageSlug"))
            .and_then(Value::as_str),
        elem.get("productSlug").and_then(Value::as_str),
        elem.get("urlSlug").and_then(Value::as_str),
    ];
    for raw in candidates.into_iter().flatten() {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return trimmed.strip_suffix("/home").unwrap_or(trimmed).to_string();
        }
    }
    String::new()
}

fn date_prefix_10(offer: &Value, field: &str) -> String {
    offer
        .get(field)
        .and_then(Value::as_str)
        .unwrap_or("")
        .chars()
        .take(10)
        .collect()
}

pub fn parse_free_games_promotions(
    raw_json: &str,
    owned: Option<&OwnedCatalog>,
) -> Result<Vec<FreeGameOffer>> {
    let root: Value = serde_json::from_str(raw_json)?;
    let elements = root
        .get("data")
        .and_then(|d| d.get("Catalog"))
        .and_then(|c| c.get("searchStore"))
        .and_then(|s| s.get("elements"))
        .and_then(Value::as_array)
        .ok_or_else(|| {
            CoreError::Api(
                "missing data.Catalog.searchStore.elements in Epic freeGamesPromotions".to_string(),
            )
        })?;

    let ownership_index = owned.map(|cat| {
        let mut exact: HashSet<(&str, &str)> = HashSet::new();
        let mut app_namespaces: HashSet<&str> = HashSet::new();
        for ent in &cat.entitlements {
            exact.insert((ent.namespace.as_str(), ent.catalog_item_id.as_str()));
        }
        for it in &cat.library_items {
            exact.insert((it.namespace.as_str(), it.catalog_item_id.as_str()));
            if is_hex_sandbox_namespace(&it.namespace)
                && (it.record_type.is_empty() || it.record_type.eq_ignore_ascii_case("APPLICATION"))
            {
                app_namespaces.insert(it.namespace.as_str());
            }
        }
        (exact, app_namespaces)
    });

    let mut active = Vec::new();
    let mut upcoming = Vec::new();

    for elem in elements {
        let promo_root = elem.get("promotions");
        let (state, picked) = if let Some(off) =
            first_zero_discount_offer(promo_root, "promotionalOffers")
        {
            ("ACTIVE", off)
        } else if let Some(off) = first_zero_discount_offer(promo_root, "upcomingPromotionalOffers")
        {
            ("UPCOMING", off)
        } else {
            continue;
        };

        let title = elem
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if title.is_empty() {
            continue;
        }

        let slug = extract_page_slug(elem);
        let offer_type = elem.get("offerType").and_then(Value::as_str).unwrap_or("");
        let namespace = elem
            .get("namespace")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let offer_id = elem
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let catalog_item_ids: Vec<String> = elem
            .get("items")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|it| it.get("id").and_then(Value::as_str).map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();

        let window = format!(
            "{}..{}",
            date_prefix_10(picked, "startDate"),
            date_prefix_10(picked, "endDate")
        );
        let store_url = if !slug.is_empty() {
            format!("https://store.epicgames.com/p/{slug}")
        } else {
            "https://store.epicgames.com/free-games".to_string()
        };
        let checkout_url = if is_safe_offer_token(&namespace) && is_safe_offer_token(&offer_id) {
            format!("https://store.epicgames.com/purchase?offers=1-{namespace}-{offer_id}")
        } else {
            store_url.clone()
        };

        if has_control_or_tab(&title)
            || has_control_or_tab(&window)
            || has_control_or_tab(&slug)
            || has_control_or_tab(&namespace)
            || has_control_or_tab(&offer_id)
            || has_control_or_tab(&store_url)
            || has_control_or_tab(&checkout_url)
            || catalog_item_ids.iter().any(|c| has_control_or_tab(c))
        {
            return Err(CoreError::Api(
                "Epic free games payload contains TAB, CR or newline".to_string(),
            ));
        }

        let owned_status = match ownership_index {
            None => "UNKNOWN".to_string(),
            Some((ref exact, ref app_namespaces)) => {
                let exact_match = if catalog_item_ids.is_empty() {
                    !namespace.is_empty()
                        && !offer_id.is_empty()
                        && exact.contains(&(namespace.as_str(), offer_id.as_str()))
                } else {
                    catalog_item_ids
                        .iter()
                        .any(|cid| exact.contains(&(namespace.as_str(), cid.as_str())))
                };
                let base_ns_match = offer_type.eq_ignore_ascii_case("BASE_GAME")
                    && app_namespaces.contains(namespace.as_str());
                if exact_match || base_ns_match {
                    "OWNED".to_string()
                } else {
                    "UNCLAIMED".to_string()
                }
            }
        };

        let offer = FreeGameOffer {
            state: state.to_string(),
            owned_status,
            title,
            window,
            slug,
            namespace,
            offer_id,
            catalog_item_ids,
            store_url,
            checkout_url,
        };
        if state == "ACTIVE" {
            active.push(offer);
        } else {
            upcoming.push(offer);
        }
    }

    active.extend(upcoming);
    Ok(active)
}

pub fn build_combined_checkout_url(offers: &[FreeGameOffer]) -> Option<String> {
    let mut seen = HashSet::new();
    let mut params = Vec::new();
    for offer in offers {
        if offer.state != "ACTIVE" || offer.owned_status == "OWNED" {
            continue;
        }
        if !is_safe_offer_token(&offer.namespace) || !is_safe_offer_token(&offer.offer_id) {
            continue;
        }
        let key = (offer.namespace.as_str(), offer.offer_id.as_str());
        if seen.insert(key) {
            params.push(format!("offers=1-{}-{}", offer.namespace, offer.offer_id));
        }
    }
    if params.is_empty() {
        None
    } else {
        Some(format!(
            "https://store.epicgames.com/purchase?{}",
            params.join("&")
        ))
    }
}

pub async fn fetch_free_games_raw(http: &Client, url: &str) -> Result<String> {
    let resp = http.get(url).send().await?;
    let status = resp.status();
    if !status.is_success() {
        return Err(CoreError::Api(format!(
            "Epic freeGamesPromotions query failed: HTTP {status}"
        )));
    }
    Ok(resp.text().await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_promotions_json() -> &'static str {
        r#"{
            "data": {
                "Catalog": {
                    "searchStore": {
                        "elements": [
                            {
                                "title": "Next Week Mystery",
                                "namespace": "ns_up",
                                "id": "off_up",
                                "items": [{"id": "cat_up"}],
                                "catalogNs": {"mappings": [{"pageSlug": "mystery-next"}]},
                                "promotions": {
                                    "promotionalOffers": [],
                                    "upcomingPromotionalOffers": [{
                                        "promotionalOffers": [{
                                            "startDate": "2026-12-03T16:00:00.000Z",
                                            "endDate": "2026-12-10T16:00:00.000Z",
                                            "discountSetting": {"discountPercentage": 0}
                                        }]
                                    }]
                                }
                            },
                            {
                                "title": "Owned Freebie",
                                "namespace": "ns_owned",
                                "id": "off_owned",
                                "items": [{"id": "cat_owned"}],
                                "productSlug": "owned-freebie/home",
                                "promotions": {
                                    "promotionalOffers": [{
                                        "promotionalOffers": [{
                                            "startDate": "2026-11-26T16:00:00.000Z",
                                            "endDate": "2026-12-03T16:00:00.000Z",
                                            "discountSetting": {"discountPercentage": 0}
                                        }]
                                    }],
                                    "upcomingPromotionalOffers": []
                                }
                            },
                            {
                                "title": "Unclaimed Freebie",
                                "namespace": "ns_free",
                                "id": "off_free",
                                "items": [{"id": "cat_free"}],
                                "catalogNs": {"mappings": [{"pageSlug": "unclaimed-freebie"}]},
                                "promotions": {
                                    "promotionalOffers": [{
                                        "promotionalOffers": [{
                                            "startDate": "2026-11-26T16:00:00.000Z",
                                            "endDate": "2026-12-03T16:00:00.000Z",
                                            "discountSetting": {"discountPercentage": 0}
                                        }]
                                    }],
                                    "upcomingPromotionalOffers": []
                                }
                            },
                            {
                                "title": "Paid Game",
                                "namespace": "ns_paid",
                                "id": "off_paid",
                                "items": [{"id": "cat_paid"}],
                                "urlSlug": "paid-game",
                                "promotions": {
                                    "promotionalOffers": [{
                                        "promotionalOffers": [{
                                            "startDate": "2026-11-26T00:00:00Z",
                                            "endDate": "2026-12-03T00:00:00Z",
                                            "discountSetting": {"discountPercentage": 50}
                                        }]
                                    }],
                                    "upcomingPromotionalOffers": []
                                }
                            }
                        ]
                    }
                }
            }
        }"#
    }

    #[test]
    fn parses_active_upcoming_paid_and_unknown_ownership() {
        let offers = parse_free_games_promotions(sample_promotions_json(), None).expect("parse ok");
        assert_eq!(offers.len(), 3);
        assert_eq!(offers[0].state, "ACTIVE");
        assert_eq!(offers[0].title, "Owned Freebie");
        assert_eq!(offers[0].owned_status, "UNKNOWN");
        assert_eq!(offers[0].slug, "owned-freebie");
        assert_eq!(
            offers[0].checkout_url,
            "https://store.epicgames.com/purchase?offers=1-ns_owned-off_owned"
        );
        assert_eq!(offers[1].state, "ACTIVE");
        assert_eq!(offers[1].title, "Unclaimed Freebie");
        assert_eq!(offers[2].state, "UPCOMING");
        assert_eq!(offers[2].title, "Next Week Mystery");
    }

    #[test]
    fn computes_owned_vs_unclaimed_and_builds_combined_checkout_url() {
        let cat = OwnedCatalog {
            library_items: vec![LibraryItem {
                namespace: "ns_owned".to_string(),
                catalog_item_id: "cat_owned".to_string(),
                app_name: Some("OwnedApp".to_string()),
                sandbox_name: "Owned Freebie".to_string(),
                record_type: "APPLICATION".to_string(),
            }],
            entitlements: Vec::new(),
        };
        let offers =
            parse_free_games_promotions(sample_promotions_json(), Some(&cat)).expect("parse ok");
        assert_eq!(offers[0].owned_status, "OWNED");
        assert_eq!(offers[1].owned_status, "UNCLAIMED");
        assert_eq!(offers[2].owned_status, "UNCLAIMED");

        let url = build_combined_checkout_url(&offers).expect("combined url");
        assert_eq!(
            url,
            "https://store.epicgames.com/purchase?offers=1-ns_free-off_free"
        );
    }

    #[test]
    fn matches_entitlements_and_base_game_hex_namespace_without_dlc_false_positives() {
        let json = r#"{
            "data": {
                "Catalog": {
                    "searchStore": {
                        "elements": [
                            {
                                "title": "Bread and Fred",
                                "offerType": "BASE_GAME",
                                "namespace": "7e95faaa77054b80828dd7d64bbeb4ff",
                                "id": "f0a333114190492c84a9decd2bb43875",
                                "items": [{"id": "afb715f343c14c7e94f21d4e50a1aab7"}],
                                "catalogNs": {"mappings": [{"pageSlug": "bread-and-fred"}]},
                                "promotions": {
                                    "promotionalOffers": [{"promotionalOffers": [{
                                        "startDate": "2026-11-26T16:00:00Z",
                                        "endDate": "2026-12-03T16:00:00Z",
                                        "discountSetting": {"discountPercentage": 0}
                                    }]}]
                                }
                            },
                            {
                                "title": "Base Via Library Namespace",
                                "offerType": "BASE_GAME",
                                "namespace": "bda8d2133655435982b9118972792328",
                                "id": "0623017cf9f341efbe07557f46beb4e8",
                                "items": [{"id": "db3f66d2299f4d9389bcecf9a7240cbc"}],
                                "catalogNs": {"mappings": [{"pageSlug": "base-ns"}]},
                                "promotions": {
                                    "promotionalOffers": [{"promotionalOffers": [{
                                        "startDate": "2026-11-26T16:00:00Z",
                                        "endDate": "2026-12-03T16:00:00Z",
                                        "discountSetting": {"discountPercentage": 0}
                                    }]}]
                                }
                            },
                            {
                                "title": "Unclaimed DLC Pack",
                                "offerType": "ADD_ON",
                                "namespace": "bda8d2133655435982b9118972792328",
                                "id": "dlc_offer_id",
                                "items": [{"id": "dlc_entitlement_uuid"}],
                                "catalogNs": {"mappings": [{"pageSlug": "dlc-pack"}]},
                                "promotions": {
                                    "promotionalOffers": [{"promotionalOffers": [{
                                        "startDate": "2026-11-26T16:00:00Z",
                                        "endDate": "2026-12-03T16:00:00Z",
                                        "discountSetting": {"discountPercentage": 0}
                                    }]}]
                                }
                            }
                        ]
                    }
                }
            }
        }"#;

        let cat = OwnedCatalog {
            library_items: vec![
                LibraryItem {
                    namespace: "7e95faaa77054b80828dd7d64bbeb4ff".to_string(),
                    catalog_item_id: "f08d52644fed4412962cfbb5d1ad792d".to_string(),
                    app_name: Some("2a86a842f0fa46d38228b590b9ea3dc5".to_string()),
                    sandbox_name: "Live".to_string(),
                    record_type: "APPLICATION".to_string(),
                },
                LibraryItem {
                    namespace: "bda8d2133655435982b9118972792328".to_string(),
                    catalog_item_id: "e0aa26672dcb40c3a137ced30ed1f160".to_string(),
                    app_name: Some("43d4ef20fcb94eb39a864d13164fe3ca".to_string()),
                    sandbox_name: "Live".to_string(),
                    record_type: "APPLICATION".to_string(),
                },
            ],
            entitlements: vec![EntitlementRecord {
                namespace: "7e95faaa77054b80828dd7d64bbeb4ff".to_string(),
                catalog_item_id: "afb715f343c14c7e94f21d4e50a1aab7".to_string(),
            }],
        };

        let offers = parse_free_games_promotions(json, Some(&cat)).expect("parse ok");
        assert_eq!(offers[0].owned_status, "OWNED");
        assert_eq!(offers[1].owned_status, "OWNED");
        assert_eq!(offers[2].owned_status, "UNCLAIMED");
        assert_eq!(
            build_combined_checkout_url(&offers).as_deref(),
            Some(
                "https://store.epicgames.com/purchase?offers=1-bda8d2133655435982b9118972792328-dlc_offer_id"
            )
        );
    }

    #[test]
    fn builds_multi_offer_checkout_url_and_deduplicates() {
        let offers = vec![
            FreeGameOffer {
                state: "ACTIVE".into(),
                owned_status: "UNCLAIMED".into(),
                title: "One".into(),
                window: "2026-11-26..2026-12-03".into(),
                slug: "one".into(),
                namespace: "ns1".into(),
                offer_id: "id1".into(),
                catalog_item_ids: vec![],
                store_url: "https://store.epicgames.com/p/one".into(),
                checkout_url: "https://store.epicgames.com/purchase?offers=1-ns1-id1".into(),
            },
            FreeGameOffer {
                state: "ACTIVE".into(),
                owned_status: "UNCLAIMED".into(),
                title: "One Dup".into(),
                window: "2026-11-26..2026-12-03".into(),
                slug: "one".into(),
                namespace: "ns1".into(),
                offer_id: "id1".into(),
                catalog_item_ids: vec![],
                store_url: "https://store.epicgames.com/p/one".into(),
                checkout_url: "https://store.epicgames.com/purchase?offers=1-ns1-id1".into(),
            },
            FreeGameOffer {
                state: "ACTIVE".into(),
                owned_status: "UNKNOWN".into(),
                title: "Two".into(),
                window: "2026-11-26..2026-12-03".into(),
                slug: "two".into(),
                namespace: "ns2".into(),
                offer_id: "id2".into(),
                catalog_item_ids: vec![],
                store_url: "https://store.epicgames.com/p/two".into(),
                checkout_url: "https://store.epicgames.com/purchase?offers=1-ns2-id2".into(),
            },
        ];
        assert_eq!(
            build_combined_checkout_url(&offers).as_deref(),
            Some("https://store.epicgames.com/purchase?offers=1-ns1-id1&offers=1-ns2-id2")
        );
    }

    #[test]
    fn rejects_control_characters_and_falls_back_when_offer_tokens_missing() {
        let bad_json = r#"{"data":{"Catalog":{"searchStore":{"elements":[{"title":"Bad\tGame","namespace":"ns","id":"id","promotions":{"promotionalOffers":[{"promotionalOffers":[{"startDate":"2026-01-01","endDate":"2026-01-08","discountSetting":{"discountPercentage":0}}]}]}}]}}}}"#;
        assert!(parse_free_games_promotions(bad_json, None).is_err());

        let no_ids = r#"{"data":{"Catalog":{"searchStore":{"elements":[{"title":"NoIDs","urlSlug":"no-ids","promotions":{"promotionalOffers":[{"promotionalOffers":[{"startDate":"2026-01-01","endDate":"2026-01-08","discountSetting":{"discountPercentage":0}}]}]}}]}}}}"#;
        let offers = parse_free_games_promotions(no_ids, None).expect("fallback ok");
        assert_eq!(
            offers[0].checkout_url,
            "https://store.epicgames.com/p/no-ids"
        );
        assert!(build_combined_checkout_url(&offers).is_none());
    }
}
