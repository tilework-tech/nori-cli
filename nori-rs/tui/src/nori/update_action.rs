//! Nori-specific update actions

/// Both packages expose the same executable names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoriPackage {
    Scoped,
    Legacy,
}

impl NoriPackage {
    fn install_args(self) -> &'static [&'static str] {
        match self {
            Self::Scoped => &["install", "-g", "@noriagentic/cli@latest"],
            Self::Legacy => &["install", "-g", "nori-ai-cli@latest"],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateAction {
    NpmGlobalLatest(NoriPackage),
    BunGlobalLatest(NoriPackage),
    Manual,
}

impl UpdateAction {
    #[cfg(any(test, not(debug_assertions)))]
    fn for_install(source: nori_installed::InstallSource, package: Option<&str>) -> Self {
        use nori_installed::InstallSource;

        // Never forward an arbitrary environment value to a global installer.
        let package = match package {
            Some("@noriagentic/cli") => NoriPackage::Scoped,
            Some("nori-ai-cli") => NoriPackage::Legacy,
            _ => return Self::Manual,
        };
        match source {
            InstallSource::Npm => Self::NpmGlobalLatest(package),
            InstallSource::Bun => Self::BunGlobalLatest(package),
            InstallSource::Unknown => Self::Manual,
        }
    }

    /// Returns the list of command-line arguments for invoking the update.
    pub fn command_args(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::NpmGlobalLatest(package) => ("npm", package.install_args()),
            Self::BunGlobalLatest(package) => ("bun", package.install_args()),
            Self::Manual => (
                "echo",
                &["Please visit https://github.com/tilework-tech/nori-cli/releases"],
            ),
        }
    }

    /// Returns string representation of the command-line arguments for invoking the update.
    pub fn command_str(self) -> String {
        let (command, args) = self.command_args();
        shlex::try_join(std::iter::once(command).chain(args.iter().copied()))
            .unwrap_or_else(|_| format!("{command} {}", args.join(" ")))
    }
}

#[cfg(not(debug_assertions))]
pub(crate) fn get_update_action() -> Option<UpdateAction> {
    let package = std::env::var("NORI_NPM_PACKAGE").ok();
    Some(UpdateAction::for_install(
        nori_installed::detect_install_source(),
        package.as_deref(),
    ))
}

#[cfg(test)]
mod tests {
    use super::UpdateAction;
    use nori_installed::InstallSource;
    use pretty_assertions::assert_eq;

    #[test]
    fn prompt_and_installer_target_the_launched_package() {
        for (source, manager) in [(InstallSource::Npm, "npm"), (InstallSource::Bun, "bun")] {
            for package in ["@noriagentic/cli", "nori-ai-cli"] {
                let action = UpdateAction::for_install(source, Some(package));
                let target = format!("{package}@latest");
                let (cmd, args) = action.command_args();
                assert_eq!(cmd, manager);
                assert_eq!(args, &["install", "-g", target.as_str()]);
                assert_eq!(
                    action.command_str(),
                    format!("{manager} install -g {target}")
                );
            }
        }
    }

    #[test]
    fn unknown_installations_offer_manual_updates() {
        for (source, package) in [
            (InstallSource::Unknown, Some("@noriagentic/cli")),
            (InstallSource::Npm, None),
            (InstallSource::Bun, Some("other-package")),
        ] {
            let (cmd, args) = UpdateAction::for_install(source, package).command_args();
            assert_eq!(cmd, "echo");
            assert!(args[0].contains("tilework-tech/nori-cli/releases"));
        }
    }
}
