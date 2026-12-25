use serde::{Deserialize, Serialize};

/// The condition under which a tag's fix is in, checkable by Nix at
/// evaluation time without network (see nix/lib.nix).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Fixed {
    /// Nothing about the lock matters (until=closed/merged/released).
    Always { detail: String },
    /// `<input>.legacyPackages.<system>.<pkg>.version` is at least `version`.
    Pkg { input: String, pkg: String, version: String },
    /// The input follows `branch` and was locked at or after `since` (Unix
    /// seconds: the fix commit's committer time). Only written once `branch`
    /// contains the fix.
    Since { input: String, branch: String, since: i64 },
    /// The input is pinned to a tag that is at least `version`.
    Ref { input: String, version: String },
}
