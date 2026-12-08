use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CliArgs {
    pub data_dir: Option<PathBuf>,
    pub workspace: Option<PathBuf>,
    pub log_level: Option<String>,
    pub protocol_urls: Vec<String>,
}

impl CliArgs {
    pub fn parse_from<I, S>(iter: I) -> Result<Self, String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut args = Self::default();
        let mut data_dir = None;
        let mut workspace = None;
        let mut log_level = None;
        let mut values = iter.into_iter();
        while let Some(value) = values.next() {
            let value = value.as_ref();
            match value {
                "--data-dir" => {
                    let next = values.next().ok_or_else(|| missing("--data-dir"))?;
                    if data_dir.replace(PathBuf::from(next.as_ref())).is_some() {
                        return Err("--data-dir was provided more than once".to_owned());
                    }
                }
                "--workspace" => {
                    let next = values.next().ok_or_else(|| missing("--workspace"))?;
                    if workspace.replace(PathBuf::from(next.as_ref())).is_some() {
                        return Err("--workspace was provided more than once".to_owned());
                    }
                }
                "--log-level" => {
                    let next = values.next().ok_or_else(|| missing("--log-level"))?;
                    if log_level.replace(next.as_ref().to_owned()).is_some() {
                        return Err("--log-level was provided more than once".to_owned());
                    }
                }
                "--help" | "-h" => {
                    return Err(
                        "usage: openflow [--data-dir <path>] [--workspace <path>] [--log-level <level>] [openflow://...]"
                            .to_owned(),
                    );
                }
                other if other.starts_with("--") => {
                    return Err(format!("unknown option: {other}"));
                }
                other if other.starts_with("openflow://") => {
                    args.protocol_urls.push(other.to_owned());
                }
                other => return Err(format!("unexpected argument: {other}")),
            }
        }
        args.data_dir = data_dir;
        args.workspace = workspace;
        args.log_level = log_level;
        Ok(args)
    }
}

fn missing(flag: &str) -> String {
    format!("{flag} requires a value")
}

#[cfg(test)]
mod tests {
    use super::CliArgs;

    #[test]
    fn parses_valid_arguments() {
        let args = CliArgs::parse_from([
            "--data-dir",
            "/tmp/openflow",
            "--workspace",
            "/tmp/project",
            "--log-level",
            "debug",
            "openflow://install?type=node&url=https%3A%2F%2Fexample.com%2Fa.js",
        ])
        .expect("valid");
        assert_eq!(
            args.data_dir.as_deref(),
            Some(std::path::Path::new("/tmp/openflow"))
        );
        assert_eq!(
            args.workspace.as_deref(),
            Some(std::path::Path::new("/tmp/project"))
        );
        assert_eq!(args.log_level.as_deref(), Some("debug"));
        assert_eq!(args.protocol_urls.len(), 1);
    }

    #[test]
    fn rejects_duplicate_flags() {
        assert!(CliArgs::parse_from(["--workspace", "/a", "--workspace", "/b"]).is_err());
    }

    #[test]
    fn rejects_unknown_flags() {
        assert!(CliArgs::parse_from(["--unknown"]).is_err());
    }
}
