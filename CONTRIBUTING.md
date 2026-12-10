# Contributing to GearLab

Use a topic branch and a pull request for changes to `main`, including maintainer changes. Do not push directly to `main`, force-push shared history, move a published tag or replace an existing release ZIP. This policy applies to all contributors; the policy file is not proof that GitHub branch protection is enabled.

1. Describe the user-visible problem and a small reproduction: family, parameters, build mode, SolidCraft **and CLI** versions. Do not attach private assemblies or local profile data.
2. Keep module series separate from basic rack profiles. Label standards, project presets and extrapolations separately. Preserve legacy inputs or document a migration.
3. Check something independent of the implementation: pitch diameter, shaft offset, tooth trace or the sign of a motion ratio. A successful API return or a plausible screenshot alone is not a geometry test.
4. Follow the [compatibility and release rules](AGENTS.md). Include the commands, ZIP hash, failures and checks **not** run in the PR.
5. Write new public documentation in English. Distinguish screenshots of the running application from model-only renders. Use project-generated visuals; link to outside catalog photographs instead of redistributing them.

For a plugin release, update the configurator crate, its lockfile and the plugin manifest together. Build and test one immutable ZIP, record the result, and tag the tested source. The Linux player has its own version. A local tag or green CI does not publish a release. After publication, verify that an unauthenticated visitor can download the actual plugin ZIP and check its SHA-256 against the tested archive.
