use std::collections::HashSet;
use std::sync::OnceLock;

/// Pure ad-network, analytics, and telemetry domains that are safe to block
/// for sub-resource requests without breaking logins, CDNs, or video playback.
pub const TRACKER_DOMAINS: &[&str] = &[
    "doubleclick.net",
    "google-analytics.com",
    "googletagmanager.com",
    "googlesyndication.com",
    "googleadservices.com",
    "adservice.google.com",
    "pagead2.googlesyndication.com",
    "ads-twitter.com",
    "analytics.tiktok.com",
    "bat.bing.com",
    "clarity.ms",
    "hotjar.com",
    "hotjar.io",
    "fullstory.com",
    "mouseflow.com",
    "crazyegg.com",
    "luckyorange.com",
    "mixpanel.com",
    "amplitude.com",
    "segment.io",
    "segment.com",
    "heapanalytics.com",
    "kissmetrics.com",
    "chartbeat.com",
    "chartbeat.net",
    "scorecardresearch.com",
    "quantserve.com",
    "quantcount.com",
    "newrelic.com",
    "nr-data.net",
    "bugsnag.com",
    "criteo.com",
    "criteo.net",
    "adnxs.com",
    "taboola.com",
    "outbrain.com",
    "pubmatic.com",
    "rubiconproject.com",
    "openx.net",
    "casalemedia.com",
    "adsrvr.org",
    "amazon-adsystem.com",
    "moatads.com",
    "adroll.com",
    "advertising.com",
    "adform.net",
    "adcolony.com",
    "applovin.com",
    "appsflyer.com",
    "branch.io",
    "braze.com",
    "demdex.net",
    "omtrdc.net",
    "2o7.net",
    "everesttech.net",
    "krxd.net",
    "bluekai.com",
    "exelator.com",
    "eyeota.net",
    "liadm.com",
    "liveintent.com",
    "indexww.com",
    "sharethrough.com",
    "smartadserver.com",
    "triplelift.com",
    "yieldmo.com",
    "33across.com",
    "mediavine.com",
    "adthrive.com",
    "revcontent.com",
    "mgid.com",
    "zedo.com",
    "popads.net",
    "popcash.net",
    "propellerads.com",
];

fn blocklist() -> &'static HashSet<&'static str> {
    static BLOCKLIST: OnceLock<HashSet<&'static str>> = OnceLock::new();
    BLOCKLIST.get_or_init(|| TRACKER_DOMAINS.iter().copied().collect())
}

/// Fast O(1) domain and parent-domain check for known tracker/ad hosts.
pub fn is_blocked(host: &str) -> bool {
    let trimmed = host.trim().trim_end_matches('.');
    if trimmed.is_empty() {
        return false;
    }
    let lowered;
    let mut candidate = if trimmed.bytes().any(|b| b.is_ascii_uppercase()) {
        lowered = trimmed.to_ascii_lowercase();
        lowered.as_str()
    } else {
        trimmed
    };
    let set = blocklist();
    if set.contains(candidate) {
        return true;
    }
    while let Some(pos) = candidate.find('.') {
        candidate = &candidate[pos + 1..];
        if set.contains(candidate) {
            return true;
        }
    }
    false
}

/// Targeted URL filters for WebView2's native C++ filter engine so normal
/// traffic pays zero IPC overhead while major tracker sub-resources are
/// intercepted immediately, even before uBlock Origin finishes waking up.
pub const WEBVIEW_FILTER_DOMAINS: &[&str] = &[
    "doubleclick.net",
    "google-analytics.com",
    "googletagmanager.com",
    "googlesyndication.com",
    "googleadservices.com",
    "adservice.google.com",
    "clarity.ms",
    "hotjar.com",
    "criteo.com",
    "adnxs.com",
    "taboola.com",
    "outbrain.com",
    "pubmatic.com",
    "rubiconproject.com",
    "openx.net",
    "casalemedia.com",
    "adsrvr.org",
    "amazon-adsystem.com",
    "scorecardresearch.com",
    "quantserve.com",
    "moatads.com",
    "mixpanel.com",
    "amplitude.com",
    "segment.io",
    "fullstory.com",
    "nr-data.net",
    "chartbeat.net",
    "bat.bing.com",
    "demdex.net",
    "omtrdc.net",
];

#[cfg(test)]
mod tests {
    use super::is_blocked;

    #[test]
    fn blocks_exact_subdomains_and_uppercase_trackers() {
        assert!(is_blocked("doubleclick.net"));
        assert!(is_blocked("stats.g.doubleclick.net"));
        assert!(is_blocked("WWW.GOOGLE-ANALYTICS.COM"));
        assert!(is_blocked("c.clarity.ms."));
        assert!(is_blocked("cdn.taboola.com"));
    }

    #[test]
    fn allows_regular_sites_and_cdns() {
        assert!(!is_blocked("youtube.com"));
        assert!(!is_blocked("www.youtube.com"));
        assert!(!is_blocked("github.com"));
        assert!(!is_blocked("discord.com"));
        assert!(!is_blocked("google.com"));
        assert!(!is_blocked(""));
    }
}
