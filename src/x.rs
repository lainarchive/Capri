use std::{collections::HashSet, env, error::Error, io, time::Duration};

use reqwest::{Client, StatusCode, Url, header::HeaderValue};
use serde::Serialize;
use serde_json::{Value, json};

const USAGE: &str = "Usage: capri x read <url|id> | user <handle> [-n N] | search <query> [-n N] (all accept --json)";
const SEARCH_QID: &str = "Yw6L66Pw54NHKuq4Dp7b4Q";
const WEB_BEARER: &str = "AAAAAAAAAAAAAAAAAAAAANRILgAAAAAAnNwIzUejRCOuH5E6I8xnZz4puTs=1Zv7ttfk8LF81IUq16cHjhLTvJu4FA33AGWWjCpTnA";

#[derive(Debug, PartialEq, Serialize)]
struct Post<'a> {
    author: &'a str,
    date: &'a str,
    text: &'a str,
    media: Vec<&'a str>,
    likes: u64,
    retweets: u64,
    url: String,
}

pub(super) async fn run(args: &[String]) -> Result<(), Box<dyn Error>> {
    let Some((command, mut rest)) = args.split_first() else {
        return Err(io::Error::other(USAGE).into());
    };
    if matches!(command.as_str(), "-h" | "--help") {
        println!("{USAGE}");
        return Ok(());
    }
    let mut target = None;
    let mut limit = None;
    let mut as_json = false;
    while let Some((arg, tail)) = rest.split_first() {
        rest = tail;
        match arg.as_str() {
            "--json" => as_json = true,
            "-n" if command != "read" && limit.is_none() => {
                let (value, tail) = rest.split_first().ok_or_else(|| io::Error::other(USAGE))?;
                limit = Some(
                    value
                        .parse::<usize>()
                        .ok()
                        .filter(|n| *n > 0)
                        .ok_or_else(|| io::Error::other("-n requires a positive integer"))?,
                );
                rest = tail;
            }
            _ if target.is_none() => target = Some(arg.as_str()),
            _ => return Err(io::Error::other(USAGE).into()),
        }
    }
    let target = target
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| io::Error::other(USAGE))?;
    let limit = limit.unwrap_or(5);
    let client = Client::builder()
        .user_agent(concat!("Capri/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let data;
    let posts = match command.as_str() {
        "read" => {
            let id = post_id(target)
                .ok_or_else(|| io::Error::other("Expected an X post URL or numeric ID"))?;
            data = client
                .get(format!("https://api.fxtwitter.com/status/{id}"))
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            vec![parse_read(&data)?]
        }
        "user" => {
            let handle = target.strip_prefix('@').unwrap_or(target);
            if handle.len() > 15 || !identifier(handle) || handle.contains('-') {
                return Err(io::Error::other("Expected an X handle").into());
            }
            let page = client
                .get(format!(
                    "https://syndication.twitter.com/srv/timeline-profile/screen-name/{handle}"
                ))
                .send()
                .await?
                .error_for_status()?
                .text()
                .await?;
            data = parse_timeline_page(&page)?;
            parse_user(&data, limit)?
        }
        "search" => {
            data = search(&client, target, limit).await?;
            parse_search(&data, limit)?
        }
        _ => return Err(io::Error::other(USAGE).into()),
    };

    if as_json {
        println!("{}", serde_json::to_string(&posts)?);
    } else {
        for post in posts {
            println!(
                "@{} | {} | {} | {} likes, {} RTs | {}{}",
                one_line(post.author),
                one_line(post.date),
                one_line(post.text),
                post.likes,
                post.retweets,
                post.url,
                if post.media.is_empty() {
                    String::new()
                } else {
                    format!(" | {}", post.media.join(" "))
                },
            );
        }
    }
    Ok(())
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn numeric_id(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
}

fn post_id(target: &str) -> Option<String> {
    if numeric_id(target) {
        return Some(target.to_owned());
    }
    let url = Url::parse(target).ok()?;
    let host = url.host_str()?;
    if !matches!(url.scheme(), "https" | "http")
        || !matches!(
            host.strip_prefix("www.").unwrap_or(host),
            "x.com" | "twitter.com" | "fxtwitter.com" | "fixupx.com"
        )
    {
        return None;
    }
    let mut parts = url.path_segments()?;
    parts.find(|segment| *segment == "status")?;
    parts.next().filter(|id| numeric_id(id)).map(str::to_owned)
}

fn parse_read(value: &Value) -> io::Result<Post<'_>> {
    let tweet = &value["tweet"];
    let missing = || io::Error::other("FxTwitter did not return a readable post");
    Ok(Post {
        author: tweet
            .pointer("/author/screen_name")
            .and_then(Value::as_str)
            .ok_or_else(missing)?,
        date: tweet["created_at"].as_str().unwrap_or_default(),
        text: tweet["text"].as_str().ok_or_else(missing)?,
        media: tweet
            .pointer("/media/all")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|m| m["url"].as_str())
            .collect(),
        likes: tweet["likes"].as_u64().unwrap_or_default(),
        retweets: tweet["retweets"].as_u64().unwrap_or_default(),
        url: tweet["url"].as_str().ok_or_else(missing)?.to_owned(),
    })
}

fn parse_timeline_page(page: &str) -> Result<Value, Box<dyn Error>> {
    let data = page
        .split_once("id=\"__NEXT_DATA__\"")
        .and_then(|(_, tail)| tail.split_once('>'))
        .and_then(|(_, tail)| tail.split_once("</script>"))
        .map(|(data, _)| data)
        .ok_or_else(|| io::Error::other("X profile timeline did not contain __NEXT_DATA__"))?;
    Ok(serde_json::from_str(data)?)
}

fn parse_user(value: &Value, limit: usize) -> io::Result<Vec<Post<'_>>> {
    let entries = value
        .pointer("/props/pageProps/timeline/entries")
        .and_then(Value::as_array)
        .ok_or_else(|| io::Error::other("X profile timeline is unavailable"))?;
    Ok(entries
        .iter()
        .filter_map(|entry| {
            let tweet = entry.pointer("/content/tweet")?;
            legacy_post(
                tweet,
                tweet["id_str"].as_str()?,
                tweet["user"]["screen_name"].as_str()?,
                None,
            )
        })
        .take(limit)
        .collect())
}

fn legacy_post<'a>(
    tweet: &'a Value,
    id: &str,
    author: &'a str,
    note: Option<&'a str>,
) -> Option<Post<'a>> {
    let media = tweet
        .pointer("/extended_entities/media")
        .or_else(|| tweet.pointer("/entities/media"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|m| {
            m.pointer("/video_info/variants")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|v| v["content_type"] == "video/mp4")
                .max_by_key(|v| v["bitrate"].as_u64().unwrap_or_default())
                .and_then(|v| v["url"].as_str())
                .or_else(|| m["media_url_https"].as_str())
        })
        .collect();
    Some(Post {
        author,
        date: tweet["created_at"].as_str().unwrap_or_default(),
        text: note.or_else(|| tweet["full_text"].as_str())?,
        media,
        likes: tweet["favorite_count"].as_u64().unwrap_or_default(),
        retweets: tweet["retweet_count"].as_u64().unwrap_or_default(),
        url: format!("https://x.com/{author}/status/{id}"),
    })
}

fn parse_search(value: &Value, limit: usize) -> io::Result<Vec<Post<'_>>> {
    let instructions = value
        .pointer("/data/search_by_raw_query/search_timeline/timeline/instructions")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            io::Error::other(
                "X did not return a search timeline; check your session or X_SEARCH_QID",
            )
        })?;
    let mut seen = HashSet::new();
    let mut posts = Vec::new();
    for instruction in instructions {
        visit_search(instruction, limit, &mut seen, &mut posts);
        if posts.len() == limit {
            break;
        }
    }
    Ok(posts)
}

fn visit_search<'a>(
    value: &'a Value,
    limit: usize,
    seen: &mut HashSet<&'a str>,
    posts: &mut Vec<Post<'a>>,
) {
    if posts.len() == limit {
        return;
    }
    if let Some(result) = value.pointer("/tweet_results/result") {
        let tweet = result.get("tweet").unwrap_or(result);
        let user = &tweet["core"]["user_results"]["result"];
        if let (Some(id), Some(author)) = (
            tweet["rest_id"].as_str(),
            user.pointer("/core/screen_name")
                .or_else(|| user.pointer("/legacy/screen_name"))
                .and_then(Value::as_str),
        ) {
            let note = tweet
                .pointer("/note_tweet/note_tweet_results/result/text")
                .and_then(Value::as_str);
            if let Some(post) = legacy_post(&tweet["legacy"], id, author, note)
                && seen.insert(id)
            {
                posts.push(post);
            }
        }
    } else if let Some(object) = value.as_object() {
        for item in object.values() {
            visit_search(item, limit, seen, posts);
        }
    } else if let Some(items) = value.as_array() {
        for item in items {
            visit_search(item, limit, seen, posts);
        }
    }
}

async fn search(client: &Client, query: &str, limit: usize) -> Result<Value, Box<dyn Error>> {
    let missing =
        || io::Error::other("X search needs X_AUTH_TOKEN and X_CT0 from a logged-in X session");
    let cookie = |name| -> io::Result<String> {
        let value = env::var(name)
            .ok()
            .filter(|v| !v.is_empty())
            .ok_or_else(missing)?;
        if !value
            .bytes()
            .all(|b| b.is_ascii_graphic() && !matches!(b, b';' | b',' | b'"' | b'\\'))
        {
            return Err(io::Error::other(format!("Invalid cookie value in {name}")));
        }
        Ok(value)
    };
    let auth = cookie("X_AUTH_TOKEN")?;
    let ct0 = cookie("X_CT0")?;
    let mut cookies = HeaderValue::from_str(&format!("auth_token={auth}; ct0={ct0}"))?;
    cookies.set_sensitive(true);
    let mut csrf = HeaderValue::from_str(&ct0)?;
    csrf.set_sensitive(true);
    let qid = env::var("X_SEARCH_QID").unwrap_or_else(|_| SEARCH_QID.to_owned());
    if !identifier(&qid) {
        return Err(io::Error::other("Invalid X_SEARCH_QID").into());
    }
    let body = search_body(query, limit);
    let request = |id: &str| {
        client
            .post(format!("https://x.com/i/api/graphql/{id}/SearchTimeline"))
            .bearer_auth(WEB_BEARER)
            .header("cookie", cookies.clone())
            .header("x-csrf-token", csrf.clone())
            .header("x-twitter-auth-type", "OAuth2Session")
            .header("x-twitter-active-user", "yes")
            .json(&body)
            .send()
    };
    let mut response = request(&qid).await?;
    if response.status() == StatusCode::NOT_FOUND {
        let current = refresh_search_qid(client, cookies.clone()).await?;
        response = request(&current).await?;
    }
    Ok(response.error_for_status()?.json().await?)
}

fn search_body(query: &str, limit: usize) -> Value {
    json!({
        "variables": {"rawQuery": query, "count": limit, "querySource": "typed_query", "product": "Top"},
        "features": {
            "rweb_video_screen_enabled": true,
            "rweb_cashtags_enabled": true,
            "profile_label_improvements_pcf_label_in_post_enabled": true,
            "responsive_web_profile_redirect_enabled": true,
            "rweb_tipjar_consumption_enabled": true,
            "verified_phone_label_enabled": false,
            "creator_subscriptions_tweet_preview_api_enabled": true,
            "responsive_web_graphql_timeline_navigation_enabled": true,
            "responsive_web_graphql_skip_user_profile_image_extensions_enabled": false,
            "premium_content_api_read_enabled": false,
            "communities_web_enable_tweet_community_results_fetch": true,
            "c9s_tweet_anatomy_moderator_badge_enabled": true,
            "responsive_web_grok_analyze_button_fetch_trends_enabled": false,
            "responsive_web_grok_analyze_post_followups_enabled": true,
            "rweb_cashtags_composer_attachment_enabled": true,
            "responsive_web_jetfuel_frame": true,
            "responsive_web_grok_share_attachment_enabled": true,
            "responsive_web_grok_annotations_enabled": true,
            "articles_preview_enabled": true,
            "responsive_web_edit_tweet_api_enabled": true,
            "graphql_is_translatable_rweb_tweet_is_translatable_enabled": true,
            "view_counts_everywhere_api_enabled": true,
            "longform_notetweets_consumption_enabled": true,
            "responsive_web_twitter_article_tweet_consumption_enabled": true,
            "content_disclosure_indicator_enabled": true,
            "content_disclosure_ai_generated_indicator_enabled": true,
            "responsive_web_grok_show_grok_translated_post": false,
            "responsive_web_grok_analysis_button_from_backend": true,
            "post_ctas_fetch_enabled": false,
            "freedom_of_speech_not_reach_fetch_enabled": true,
            "standardized_nudges_misinfo": true,
            "tweet_with_visibility_results_prefer_gql_limited_actions_policy_enabled": true,
            "longform_notetweets_rich_text_read_enabled": true,
            "longform_notetweets_inline_media_enabled": true,
            "responsive_web_grok_image_annotation_enabled": true,
            "responsive_web_grok_imagine_annotation_enabled": true,
            "responsive_web_grok_community_note_auto_translation_is_enabled": false,
            "responsive_web_enhance_cards_enabled": false
        },
        "fieldToggles": {
            "withPayments": true, "withAuxiliaryUserLabels": true, "withArticleRichContentState": true,
            "withArticlePlainText": true, "withArticleSummaryText": true, "withArticleVoiceOver": true,
            "withGrokAnalyze": true, "withDisallowedReplyControls": true
        }
    })
}

async fn refresh_search_qid(
    client: &Client,
    cookies: HeaderValue,
) -> Result<String, Box<dyn Error>> {
    let page = client
        .get("https://x.com/home")
        .header("cookie", cookies)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let missing = || {
        io::Error::other(
            "SearchTimeline returned 404 and its current query ID was not found in X's main bundle; set X_SEARCH_QID",
        )
    };
    let url = main_bundle(&page).ok_or_else(missing)?;
    let js = client
        .get(url)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    search_id_in_bundle(&js)
        .map(str::to_owned)
        .ok_or_else(|| missing().into())
}

fn main_bundle(page: &str) -> Option<&str> {
    page.split('"')
        .filter(|s| s.starts_with("https://abs.twimg.com/") && s.ends_with(".js"))
        .find(|s| {
            s.rsplit('/').next().is_some_and(|name| {
                name.starts_with("main.") || name.starts_with("entry-client-logged-in")
            })
        })
}

fn search_id_in_bundle(js: &str) -> Option<&str> {
    const OPERATION: &str = "operationName:\"SearchTimeline\"";
    js.match_indices(OPERATION).find_map(|(index, _)| {
        let before = js[..index].rsplit('}').next().unwrap_or_default();
        let after = js[index + OPERATION.len()..]
            .split('}')
            .next()
            .unwrap_or_default();
        let near = before
            .rsplit_once("queryId:\"")
            .filter(|(_, tail)| tail.len() <= 400)
            .or_else(|| {
                after
                    .split_once("queryId:\"")
                    .filter(|(head, _)| head.len() <= 400)
            });
        near.and_then(|(_, tail)| {
            let (id, _) = tail.split_once('"')?;
            identifier(id).then_some(id)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_fx_post() {
        let value = json!({"tweet": {
            "author":{"screen_name":"jack"}, "created_at":"date", "text":"hello\nworld",
            "media":{"all":[{"url":"https://pbs.twimg.com/photo.jpg"}]},
            "likes":12, "retweets":3, "url":"https://x.com/jack/status/20"
        }});
        assert_eq!(
            parse_read(&value).unwrap(),
            Post {
                author: "jack",
                date: "date",
                text: "hello\nworld",
                likes: 12,
                retweets: 3,
                media: vec!["https://pbs.twimg.com/photo.jpg"],
                url: "https://x.com/jack/status/20".into(),
            }
        );
        assert_eq!(
            post_id("https://x.com/jack/status/20/photo/1?s=20").as_deref(),
            Some("20")
        );
        assert_eq!(
            post_id("https://fixupx.com/jack/status/20").as_deref(),
            Some("20")
        );
        assert_eq!(post_id("https://other.test/jack/status/20"), None);
    }

    #[test]
    fn read_embedded_profile_timeline() {
        let html = r#"<script id="__NEXT_DATA__" type="application/json">
        {"props":{"pageProps":{"timeline":{"entries":[{"type":"cursor"},{"content":{"tweet":{
            "id_str":"21","user":{"screen_name":"jack"},"full_text":"a clip","favorite_count":4,
            "extended_entities":{"media":[{"video_info":{"variants":[
                {"content_type":"video/mp4","bitrate":100,"url":"low.mp4"},
                {"content_type":"video/mp4","bitrate":200,"url":"high.mp4"}
            ]}}]}
        }}}]}}}}</script>"#;
        let value = parse_timeline_page(html).unwrap();
        let posts = parse_user(&value, 1).unwrap();
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0].url, "https://x.com/jack/status/21");
        assert_eq!(posts[0].text, "a clip");
        assert_eq!(posts[0].media, ["high.mp4"]);
    }

    #[test]
    fn read_graphql_search_timeline() {
        let item = json!({"itemContent":{"tweet_results":{"result":{"tweet":{
            "rest_id":"22","core":{"user_results":{"result":{"core":{"screen_name":"jack"}}}},
            "legacy":{"full_text":"short","retweet_count":9},
            "note_tweet":{"note_tweet_results":{"result":{"text":"full text"}}}
        }}}}});
        let value = json!({"data":{"search_by_raw_query":{"search_timeline":{"timeline":{
            "instructions":[{"entries":[{"content":{"items":[{"item":item},{"item":item}]}}]}]
        }}}}});
        let posts = parse_search(&value, 5).unwrap();
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0].text, "full text");
        assert_eq!(posts[0].retweets, 9);
    }

    #[test]
    fn find_search_operation_in_main_bundle() {
        let page = r#"<script src="https://abs.twimg.com/responsive-web/client-web/main.123.js"></script>"#;
        assert_eq!(
            main_bundle(page),
            Some("https://abs.twimg.com/responsive-web/client-web/main.123.js")
        );
        let js = r#"x={queryId:"other",operationName:"Other"};s={queryId:"fresh-123",operationName:"SearchTimeline"}"#;
        assert_eq!(search_id_in_bundle(js), Some("fresh-123"));
        assert_eq!(
            search_id_in_bundle(r#"s={operationName:"SearchTimeline",queryId:"fresh_456"}"#),
            Some("fresh_456")
        );
    }
}
