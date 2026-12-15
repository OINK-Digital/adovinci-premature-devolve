# Windows preview workflow

- The user works in the portable preview at `dist/AdoVinci/adovinci.exe`. Keep this launch path stable. No installer is in use.
- For app updates, refresh that same preview executable and verify its hash against the compiled release before reporting delivery. Keep rollback copies outside the launch folder. Do not direct the user to dated copies or Cargo build folders.
- If the preview is open, leave it and any background work such as proxy creation alone. Finish the source changes first, then tell the user the update is pending and ask them to let their work finish, save the project, and close the app. Wait for them to close it before compiling and replacing the portable executable.
- Deliver updates in place at `dist/AdoVinci/adovinci.exe`. Do not create a separate release package or alternate launch executable. After verifying the replacement, tell the user to reopen the same executable.
- Respect the user's restrictions on builds and tests. If a restriction prevents delivery, explain what remains before calling the update complete.
- Do not run `npm run build` or `npm run dev`. The user runs the dev server when developing projects.
- Do not run frontend, interaction, upload, browser, build, or visual tests unless the user explicitly asks. The user runs those checks and provides feedback.
