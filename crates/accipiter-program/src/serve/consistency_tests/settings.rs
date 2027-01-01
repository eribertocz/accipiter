//! The text of the configuration of a replica of a consistency case.

use std::path::Path;

use super::documents::DATA_SOURCE;

/// The configuration over `stores`, with the local place `local_temp`; `cached`, with the result cache
/// and its shared tier, and with `jobs`, offering jobs.
pub(super) fn text(stores: &str, local_temp: &Path, cached: bool, jobs: bool) -> String {
    let cache = if cached {
        "[cache]\nenabled = true\n\n[cache.memory]\nmax_bytes = 134217728\n\n\
         [cache.shared]\nmax_bytes = 134217728\nlookup_timeout_ms = 1000\n\
         encryption_key = \"secret:accipiter_cache_key\"\n\n"
    } else {
        ""
    };
    let jobs = if jobs {
        "[jobs]\nencryption_key = \"secret:accipiter_jobs_key\"\n\
         max_stored_bytes_per_user = \"64MB\"\nmax_stored_bytes_total = \"256MB\"\n\n"
    } else {
        ""
    };
    let local_temp = local_temp.to_string_lossy().replace('\\', "/");
    format!(
        "business_time_zone = \"UTC\"\nenvironment = \"development\"\n\n\
         [identity]\nresource = \"https://a.test.example\"\ndev_issuer = true\n\n\
         [doors.api]\nenabled = false\n\n\
         [limits.defaults]\ntimeout_seconds = 30\nmax_rows = 1000000\n\
         max_result_bytes = \"512MB\"\nrequests_per_minute = 100000\n\
         concurrent_requests = 8\nworkers = 1\nworker_memory = \"1GB\"\n\
         worker_threads = 1\nworker_temp = \"1GB\"\n\n\
         {cache}{jobs}{stores}\n\
         [secrets]\ndirectory = \"secrets\"\n\n\
         [storage.local_temp]\npath = \"{local_temp}\"\nmax_bytes = \"1GB\"\n\n\
         [storage]\nowner_digest_key = \"secret:accipiter_owner_digest_key\"\n\n\
         [receipts]\nsigning_key = \"secret:accipiter_receipt_key\"\n\n\
         [audit]\nretention_days = 1825\nconfirm_timeout_ms = 30000\n\
         sealed_key = \"secret:accipiter_audit_master_key\"\n\
         seal_signing_key = \"secret:accipiter_audit_seal_key\"\n\n\
         [sessions]\nsigning_key = \"secret:accipiter_session_key\"\n\
         publication_poll_seconds = 10\n\n\
         [executors.duckdb.sources.\"{DATA_SOURCE}\"]\n\
         credentials = \"secret:conformance_read\"\n"
    )
}
