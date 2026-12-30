//! Paths from the installer.

use derive_more::Display;

/// A path below some folder: not empty, with `/` between its names, and none of them empty, `.` or `..`.
#[derive(Clone, Debug, Display, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct RelativePath(String);

impl RelativePath {
    /// Longer than any path that a file system takes, so that nothing that walks a tree of them goes deeper.
    const MAX_LEN: usize = 1024;

    /// `None` if the text is no such path.
    pub(crate) fn new(path: &str) -> Option<Self> {
        let good = |name: &str| !matches!(name, "" | "." | "..") && !name.contains('\0');
        (path.len() <= Self::MAX_LEN && path.split('/').all(good)).then(|| Self(path.to_owned()))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    /// The names of the folders that lead to it, and its own.
    pub(crate) fn names(&self) -> impl DoubleEndedIterator<Item = &str> {
        self.0.split('/')
    }

    /// Whether a link here to `target` stays below the folder. Such a target can start with `..`, but not have it further back,
    /// where it would leave what another link leads to instead of the folder that is written there.
    pub(crate) fn may_link_to(&self, target: &str) -> bool {
        let up = target.split('/').take_while(|name| *name == "..").count();
        let rest: Vec<_> = target.split('/').skip(up).collect();
        !target.is_empty()
            && up < self.names().count()
            && (rest.is_empty() || Self::new(&rest.join("/")).is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_paths_below_a_folder_are_taken() {
        for good in ["a", "a/b", "a b/c.d", "..a/b..", "ヒラギノ"] {
            assert!(RelativePath::new(good).is_some(), "{good}");
        }
        for bad in [
            "", "/a", "a/", "a//b", ".", "..", "a/..", "a/../b", "./a", "a\0b",
        ] {
            assert!(RelativePath::new(bad).is_none(), "{bad:?}");
        }
        assert!(RelativePath::new(&"a/".repeat(600)).is_none());
    }

    #[test]
    fn links_stay_below_the_folder() {
        let link = RelativePath::new("a/b/link").unwrap();
        for good in ["c", "c/d", "../c", "../../c", "..", "../.."] {
            assert!(link.may_link_to(good), "{good}");
        }
        for bad in [
            "",
            "/etc",
            "../../../c",
            "../../..",
            "c/../../../../d",
            "c/..",
            "./c",
        ] {
            assert!(!link.may_link_to(bad), "{bad:?}");
        }
    }
}
