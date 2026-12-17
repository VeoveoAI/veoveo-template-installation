---
name: lore
description: "Clone, change, commit and push Lore repositories with the Veoveo CLI; create one; bring a Git checkout into Lore."
---

# Lore repositories

`VEOVEO_LORE_REMOTE` names the installation's private Lore endpoint.
The Computer's runtime signs in as its owner. `veoveo lore` acts as the owner
on each repository the owner can reach: their own, and those shared with them or with a
group they belong to. A share or a membership change while the Computer runs reaches
it within five minutes.
`LORE_ACCESS_TOKEN` holds only a placeholder that the sandbox's proxy replaces in
Lore's requests; never copy it elsewhere.
`veoveo --non-interactive --json lore login` verifies the current managed sign-in without
opening an approval flow. A human can run `veoveo --interactive lore login --reauthenticate`
and open the printed device approval URL in their browser. Lore stores that sign-in
separately and the Computer continues to use the owner's managed credentials for
its configured remote. Use `--non-interactive` in agent automation.
Use `veoveo lore repositories` to list readable repositories through the Hub's Repo tool. Clone by name or ID
with `veoveo lore clone <repository> <destination>`. An exact ID can be cloned even if
the list is unavailable, and Lore still checks the grant. Add `--branch <branch>` to
clone another branch. The owner or agent chooses the repository, branch and destination.

To create a shared repository, run `veoveo lore create <name>`, then clone its returned ID.
To create a shared repository from an existing directory, run
`veoveo lore init <directory> --remote "$VEOVEO_LORE_REMOTE/<name>"`.
To create an offline repository, use `veoveo lore init <directory>`.

In the checkout, use `veoveo lore status` to scan for changes,
`veoveo lore stage .` to stage them, `veoveo lore commit -m "<message>"` to record a
revision and `veoveo lore push` to publish it. `veoveo lore sync` updates the checkout,
while `veoveo lore diff` and `veoveo lore history` inspect the changes and revisions.
Use `veoveo lore branch list` to see branches, `veoveo lore branch create <name>`
to create and enter a branch, and `veoveo lore branch switch <name>` to switch.
Use the standalone Lore CLI for other native operations such as link management
or merge resolution.

To show a person a pushed file, give them its page on the Hub,
`<Hub>/view/lore/<repository ID>/<branch>/<path>`, where `<Hub>` is the Hub's origin,
`COMPUTER_HUB_URL` without its path. It opens for whoever is signed in with a grant on the
repository: an HTML file runs as itself with the files beside it, and any other file opens
in a viewer chosen by its name. It needs no server and no hosting.
Git works as usual for other sources. To bring a Git checkout into Lore, first add
`.git/` to a `.loreignore` file at its top, because Lore leaves out only what that file
lists and an ignore rule does not remove what is already committed; then run
`veoveo lore init . --remote "$VEOVEO_LORE_REMOTE/<name>"` in it.
Source reaches remote followers only after explicit commit and push, not file saves
or local commits alone.
