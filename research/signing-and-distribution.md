# Signing and distribution (macOS, Windows)

Research for [issue #13](https://github.com/padgettrowell/Rejive-v2/issues/13). Researched 2026-12-03. Findings feed [Packaging and distribution (#16)](https://github.com/padgettrowell/Rejive-v2/issues/16).

**Question:** What does it take to ship an unpackaged Rejive binary that users can run without scary warnings, on each platform? Covers macOS Developer ID signing and notarisation, Windows code signing for an individual in Australia, Windows media flyout identity for a portable exe, and installer options.

Context assumed: portable (no installer) is a strong preference; the binary is about 20 MiB; Windows Portable mode keeps state in a `Rejive-data` folder beside the exe; OS media integration uses souvlaki (SMTC on Windows, `MPNowPlayingInfoCenter` on macOS).

Each source shows the date the page itself reports (`ms.date`, published date, or release date).

## TL;DR

1. **macOS: USD 99/year buys everything.** Apple Developer Program membership (individuals can enrol) gives a Developer ID certificate. Notarisation itself is free. `rcodesign` can sign, notarise and staple from Linux, Windows or macOS CI using an App Store Connect API key. Ship a `.app` inside a `.dmg` or `.zip`. A bare binary can be notarised but **can't be stapled**, so Gatekeeper must reach Apple online at first launch.
2. **macOS without signing:** since macOS Sequoia (15) there is no Control-click bypass. Users must open System Settings > Privacy & Security and click "Open Anyway".
3. **Windows: Azure Artifact Signing (formerly Trusted Signing) is not open to an individual in Australia.** Public Trust certificates for individual developers are limited to the US and Canada. Australian *organisations* are eligible. That needs a legal business entity with a website, an email on its own domain, and a business identifier. Whether an Australian sole trader with an ABN passes is **not documented**. Basic tier is USD 9.99/month (5,000 signatures).
4. **Windows: the individual-eligible alternatives are CA certificates.** Examples: Certum "Open Source Code Signing in the Cloud" (€49, individual, SimplySign cloud key, 5,000 signatures/month) or SSL.com IV (individual-validated) code signing. Since 2026-03-01, code-signing certificates last at most 460 days. Keys must live in an HSM, token or cloud signer. Unattended CI signing depends on the CA's cloud API.
5. **SmartScreen: signing doesn't remove the first-download warning.** It shows the publisher name, and reputation then builds on the certificate rather than per file hash. EV no longer gives instant reputation (Microsoft, 2026). An unsigned exe starts at zero reputation on every release. On Windows 11, Smart App Control blocks unsigned files that have no reputation.
6. **Media flyout identity for a portable exe:** Microsoft documents a shortcut that carries the AUMID (`System.AppUserModel.ID`) as the supported way. A portable app can create its own Start-menu shortcut at runtime (no installer needed). Whether the registry-only route (`HKCU\Software\Classes\AppUserModelId\<id>`) is enough is still **unverified**. Package identity through a sparse package also works, but needs a signed MSIX and a registration step.
7. **Installers:** zip (portable) costs nothing extra. MSIX needs a trusted signature to install. MSI/EXE works through the Microsoft Store, whose developer accounts are now free. winget accepts zip-wrapped portable exes. On macOS, `.dmg` is the only stapleable container for a drag-install `.app`. A `.zip` works too, provided the `.app` inside was stapled first.

## macOS

### Developer ID and cost

- **Fee:** "The Apple Developer Program annual fee is 99 USD … in local currency where available. Prices may vary by region and are listed in local currency during the enrollment process." Individuals and sole proprietors can enrol under their personal legal name ([Apple: Enrollment](https://developer.apple.com/support/enrollment/), fetched 2026-12-03). Third-party sources put the Australian price at AUD 149. Apple shows the real local price only during enrolment, so this is **not confirmed** from Apple.
- **Who can create the certificate:** "you must be the Account Holder of your development team in the Apple Developer Program in order to generate this certificate" ([Apple: Developer ID](https://developer.apple.com/developer-id/)). An individual member is their own Account Holder.
- **Notarisation** costs nothing beyond membership. Since macOS 10.15, "all software built after June 1, 2019, and distributed with Developer ID must be notarized." The software must use a Developer ID certificate, the Hardened Runtime, a secure timestamp, and must not include `get-task-allow` ([Apple: Notarizing macOS software before distribution](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution)).
- **Tooling:** Apple's notary service has only accepted uploads from `notarytool` or Xcode 14+ since 2023-11-01 (same page).

### What can be notarised and stapled

From [Apple: Customizing the notarization workflow](https://developer.apple.com/documentation/security/customizing-the-notarization-workflow):

- "The notary service accepts disk images (UDIF format), signed flat installer packages, and ZIP archives."
- Stapling attaches the ticket "so that Gatekeeper can find the ticket even when a network connection isn't available". It works on an "app, bundle, disk image, or flat installer package".
- "While you can notarize a ZIP archive, you can't staple to it directly. Instead, run stapler against each item that you added to the archive. Then create a new ZIP file containing the stapled items."
- "**Although tickets are created for standalone binaries, it's not currently possible to staple tickets to them.**"

So a bare Mach-O binary is viable but weaker. It can be signed and notarised (zipped for upload), but Gatekeeper must fetch the ticket online at first launch. A `.app` bundle can carry its ticket. The bundle is also where Control Center's Now Playing name and icon come from ([research/os-media-integration](https://github.com/padgettrowell/Rejive-v2/blob/research/os-media-integration/research/os-media-integration.md)). A `.app` is still "portable" on macOS: it's a self-contained folder the user drags anywhere.

### CI tooling: `rcodesign` vs `codesign`/`notarytool`

- **Apple's tools** (`codesign`, `xcrun notarytool`, `xcrun stapler`) need a macOS runner. `notarytool` authenticates with an App Store Connect API key, an Apple ID with an app-specific password, or a stored keychain profile.
- **`rcodesign`** (crate `apple-codesign`) is a pure-Rust reimplementation. It supports "Signing Mach-O binaries", "Signing, notarizing, and stapling directory bundles (e.g. `.app`)", the same for `.pkg` and `.dmg`, and "Notarizing zip files". It works "from non-Apple operating systems (like Linux, Windows, and BSDs)" ([rcodesign docs](https://gregoryszorc.com/docs/apple-codesign/main/apple_codesign.html)).
  - Signing: `rcodesign sign --p12-file developer-id.p12 --code-signature-flags runtime …` (`runtime` enables the Hardened Runtime). It signs nested bundles and Mach-Os recursively by default ([signing docs](https://gregoryszorc.com/docs/apple-codesign/main/apple_codesign_rcodesign_signing.html)).
  - Notarising: `rcodesign notary-submit --api-key-file key.json --staple <path>`. This needs an App Store Connect API key (issuer ID, key ID, private key), and the "Developer" role "should be sufficient" ([getting started](https://gregoryszorc.com/docs/apple-codesign/main/apple_codesign_getting_started.html)).
  - The certificate can come from a `.p12`/PEM file, a smart card (YubiKey), PKCS#11, or a remote-signing mode in which CI asks another machine to produce the signature.
  - **Maintenance:** the latest release is 0.29.0 (2024-11-29). The repo (`indygreg/apple-platform-rs`) was last pushed on 2026-10-17. It works, but it hasn't had a release in two years.

### What users see without signing

- **Apple Silicon** won't run unsigned native code at all. An ad-hoc signature is enough, and the linker adds one automatically for arm64 builds ([Apple: Embedding a helper tool in a sandboxed app](https://developer.apple.com/documentation/xcode/embedding-a-helper-tool-in-a-sandboxed-app)). An ad-hoc signature does nothing for Gatekeeper.
- **macOS Sequoia (15) and later:** "users will no longer be able to Control-click to override Gatekeeper when opening software that isn't signed correctly or notarized. They'll need to visit System Settings > Privacy & Security to review security information for software before allowing it to run" ([Apple Developer News, 2024-08-06](https://developer.apple.com/news/?id=saqachfa)).
- **The override flow:** try to open the app → System Settings → Privacy & Security → "Open Anyway" → confirm. After that, "the app is now saved as an exception". The warning says macOS "can't verify that the app is free of malware" ([Apple Support: Safely open apps on your Mac, 2026-05-27](https://support.apple.com/en-us/102445)). On managed Macs the setting may be unavailable.

## Windows

### Azure Artifact Signing (formerly Trusted Signing)

**Eligibility.** This is the key finding for this project:

> "Public Trust certificates are available to organizations in the United States, Canada, the European Union, the United Kingdom, Australia, New Zealand, Japan, South Korea, Singapore, Switzerland, Norway, and Israel. **Individual developers must be located in the United States or Canada.**"
> ([MS Learn: Quickstart: Set up Artifact Signing](https://learn.microsoft.com/en-us/azure/artifact-signing/quickstart), ms.date 2026-05-21, updated 2026-11-20)

- **An individual developer in Australia can't get a Public Trust certificate.** Private Trust certificates have no geographic limit, but they are for an organisation's internal use (App Control policies). Windows doesn't trust them publicly, so they don't help with SmartScreen.
- **The organisation route is open in Australia.** Organisation validation asks for the legal business entity's name, a website belonging to the entity, a primary email "on a domain owned by the legal business entity", a "Business Identifier", and the business address. A named individual also completes personal ID verification (same page). Processing takes "from 1 to 30 business days". Documents must have been issued in the past 12 months.
  - The docs don't say whether an Australian sole trader (ABN, no company) counts as an "organization". The certificate's CN/O is always the validated legal name; a custom CN/O isn't allowed ([FAQ](https://learn.microsoft.com/en-us/azure/artifact-signing/faq), ms.date 2026-11-17). For a sole trader that would most likely be the person's own name or registered business name. **Unverified.**
- **A paid Azure subscription is required:** free, trial and sponsored subscriptions are not supported (FAQ).

**Cost** (Azure Retail Prices API, meter names still say "Trusted Signing", effective 2024-06-01, queried 2026-12-03):

| Tier | Price | Included signatures/month | Certificate profiles | Overage |
| --- | --- | --- | --- | --- |
| Basic | USD 9.99/month | 5,000 | 1 of each type | USD 0.005/signature |
| Premium | USD 99.99/month | 100,000 | 10 of each type | USD 0.005/signature |

- The [pricing page](https://azure.microsoft.com/en-us/pricing/details/artifact-signing/) confirms the quotas.
- Microsoft's SmartScreen page says "Starts at $9.99/month".
- Billing is not pro-rated: the full month is charged from account creation (FAQ).
- Basic comes to about USD 120/year.

**Mechanics and CI.**

- **Short-lived certificates:** they "are renewed daily and are valid for only 72 hours", so a timestamp is "critical". Use `http://timestamp.acs.microsoft.com` ([Certificate management](https://learn.microsoft.com/en-us/azure/artifact-signing/concept-certificate-management), ms.date 2026-09-30).
- **Integrations:** SignTool with the Artifact Signing dlib, the GitHub Action [`Azure/artifact-signing-action`](https://github.com/azure/artifact-signing-action) (active, pushed 2026-12-02), Azure DevOps, PowerShell, and an SDK ([Signing integrations](https://learn.microsoft.com/en-us/azure/artifact-signing/how-to-signing-integrations), ms.date 2026-05-14). The SignTool route runs on Windows (SignTool from Windows SDK 10.0.2261.755+, .NET 8).
- **Keys:** they never leave Microsoft's HSMs. No EV certificates, "no plan to issue EV certificates in the future" (FAQ).
- **Root programme status:** "Artifact Signing code-signing certificate authorities (CAs) are scheduled for removal from the Common CA Database (CCADB). Although Microsoft no longer includes these CAs in the Trusted Root Program, they remain on the Windows Platform Trust List. Windows continues to trust certificates that chain to these CAs" (Certificate management page). Signatures remain valid on Windows. See the note under *Microsoft Store* for one consequence.

### CA-issued OV / IV certificates (available to an individual in Australia)

- **Validity cap:** CA/Browser Forum ballot CSC-31 (adopted 2025-11-17): "for Code Signing Certificates issued on or after March 1st, 2026, the validity period MUST NOT exceed 460 days" ([CA/B Forum ballot CSC-31](https://cabforum.org/2025/11/17/ballot-csc-31-maximum-validity-reduction)). So these are effectively annual purchases.
- **Key storage:** keys must be generated and kept in hardware (a token or smart card, or the CA's cloud HSM). That has been an industry requirement since 2023; no `.pfx` file on a CI runner. CI therefore depends on the CA's cloud-signing service.
- **Offers that accept an individual** (prices fetched 2026-12-03, ex-tax unless noted):
  - **Certum "Open Source Code Signing in the Cloud"**: €49.00. Issued to a natural person, prefixed "Open Source Developer". The key is held in the SimplySign cloud, with access codes generated by a mobile app. "certificate usage limit of 5000 signatures per month". The page doesn't say whether signing can run unattended in CI ([Certum shop](https://shop.certum.eu/open-source-code-signing-on-simplysign.html)). A physical card-and-reader version costs €69 ([Certum shop](https://shop.certum.eu/open-source-code-signing.html)).
  - **SSL.com**: OV code signing is USD 129/yr but needs "business registration documentation". Individuals are pointed to "IV Code Signing … No business entity required". Unattended CI signing uses eSigner cloud signing, a separate subscription with no listed price ([SSL.com](https://www.ssl.com/certificates/code-signing/buy/)).
- **EV** costs more and requires an organisation. It no longer affects SmartScreen (below).

### SmartScreen: signed vs unsigned portable exe

From [MS Learn: SmartScreen reputation for Windows app developers](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation) (ms.date 2026-05-04):

| Certificate | First-download behaviour |
| --- | --- |
| Microsoft Store | No warning |
| Valid OV/EV | "Warning — app flagged as unrecognized until reputation accumulates; verified publisher name is displayed" |
| No signature | "Warning — 'Windows protected your PC'; User must choose 'Run anyway'… Enterprise policy can prevent continuation entirely." |
| Self-signed | Same as no signature |

- "EV certificates no longer bypass SmartScreen … Paying a premium for EV solely to avoid SmartScreen warnings is no longer justified."
- Reputation builds as downloads accumulate. "There is no exact threshold, but it can take several weeks and hundreds of clean installs from a wide audience."
- Unsigned: "SmartScreen reputation must build for each new version … starting with zero reputation". Signed: "certificate reputation [can] build, potentially avoiding warnings on new files signed by the same trusted certificate."
- "Use a consistent signing identity — changing your signing certificate affects the publisher trust signal." This matters if Rejive changes signer later, for example from a Certum individual certificate to Artifact Signing under a business.
- "There is no need (or mechanism) to manually submit a file for SmartScreen reputation review for consumer endpoints."
- **Smart App Control (Windows 11)** "will block execution of unsigned files unless the file has a positive reputation" and applies to all executables, not just downloads.

A portable exe and an installer are treated the same way here: SmartScreen judges whichever file the user downloads and runs. A zip doesn't avoid it. When the user extracts the exe, it is the file being judged.

### Media flyout identity for an unpackaged exe

Background from [research/os-media-integration](https://github.com/padgettrowell/Rejive-v2/blob/research/os-media-integration/research/os-media-integration.md): with no resolvable identity, the flyout shows the session as "Unknown app" with no icon (souvlaki #67, mpv#14338; both secondary, empirical).

What Microsoft documents ([MS Learn: AppUserModelIDs](https://learn.microsoft.com/en-us/windows/win32/shell/appids), ms.date 2018-05-31):

- **Runtime AUMID:** `SetCurrentProcessExplicitAppUserModelID` must be called "during an application's initial startup routine before the application presents any UI". A window-level AUMID can also be set through `SHGetPropertyStoreForWindow`, and it overrides the process one.
- **Matching shortcut:** an app that uses an explicit AUMID "must also assign the same AppUserModelID to all running windows or processes, shortcuts, and file associations". The shortcut carries it in `System.AppUserModel.ID`. "If a shortcut exists … the command line, icon, and text of the shortcut are used". Without a shortcut, a window can supply `RelaunchDisplayNameResource` / `RelaunchIconResource` (documented for the taskbar, not the media flyout).
- **Installer optional:** the docs mention MSI's `MsiShortcutProperty` as one way to set the property, but a shortcut is just a `.lnk` file made through `IShellLink` + `IPropertyStore`. So a portable exe can create `%APPDATA%\Microsoft\Windows\Start Menu\Programs\Rejive.lnk` with the AUMID itself on first run. That writes outside the `Rejive-data` folder, which matters for Portable mode's "leave no trace" expectation.

Options for a portable exe, in order of how well they're documented:

1. **Self-created Start-menu shortcut + runtime AUMID.** This is the documented model, and the playwire crate's README reports it working for the media flyout. It touches `%APPDATA%`. It could be opt-in, or done only in Installed mode.
2. **Registry-only AUMID** (`HKCU\Software\Classes\AppUserModelId\<id>` with `DisplayName`/`IconUri`). Toasts use this, and `rune-notify` already writes it. **Unverified for the media flyout.** It touches HKCU. It's cheap to test in a prototype.
3. **Package identity through a sparse package** ("packaging with external location") ([MS Learn](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/grant-identity-to-nonpackaged-apps), ms.date 2026-10-03).
   - The exe gains identity from a small identity MSIX. The exe needs a matching `msix` element in its manifest.
   - "the identity package must be signed with a certificate that is trusted on the target computer … a production certificate … will be required".
   - It is registered with `Add-AppxPackage -ExternalLocation` or `PackageManager.AddPackageByUriAsync`, which an app could call on itself.
   - The external location is fixed at registration, so moving the portable folder breaks it.
   - Heaviest option. Requires signing.
4. **Do nothing:** "Unknown app", no icon. Media keys and controls still work.

### Installer options and their signing and size costs

| Format | Platform | Signing need | Notes |
| --- | --- | --- | --- |
| `.zip` of exe (portable) | Windows | Optional: sign the exe | Smallest. No install step. SmartScreen judges the exe. winget supports zip archives with `NestedInstallerType: portable` (winget 1.5+), adding a PATH alias ([winget installer schema 1.12](https://github.com/microsoft/winget-pkgs/blob/master/doc/manifest/schema/1.12.0/installer.md)). |
| MSI (e.g. WiX) / EXE (Inno, NSIS) | Windows | Sign the installer and the exe | Can create the AUMID shortcut. The Store accepts these, but "The binary and all of its PE files must be digitally signed with a code signing certificate that chains up to … the Microsoft Trusted Root Program", silent install is required, and a versioned URL is hosted by us ([MS Learn: MSI/EXE requirements](https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/msi/app-package-requirements)). Given that Artifact Signing CAs have left the Trusted Root Program, it's **unclear** whether Artifact-signed MSI/EXE still pass Store certification. |
| MSIX | Windows | Must be signed by a trusted certificate to install; **the Store re-signs for free** | Gives package identity (media flyout name/icon). Store-distributed MSIX: "Free Microsoft code signing and CDN hosting" and no SmartScreen warning. Store developer accounts now have "no registration fees" for individuals or companies ([MS Learn: open a developer account](https://learn.microsoft.com/en-us/windows/apps/publish/partner-center/open-a-developer-account), ms.date 2026-10-29). Not portable: state would move to package storage, which conflicts with Portable mode. |
| `.app` in `.dmg` | macOS | Developer ID sign the `.app`; notarise and staple the `.dmg` | The usual drag-to-Applications flow. Works offline after stapling. |
| `.app` in `.zip` | macOS | Sign the `.app`, notarise the zip, staple the `.app`, re-zip | Equivalent to a `.dmg`, without the window. |
| `.pkg` | macOS | Needs a separate Developer ID **Installer** certificate | Not needed for a self-contained app. |
| Bare binary | macOS | Sign + notarise; can't staple | Needs a network connection at first launch. No bundle, so no Now Playing name or icon. |

**Size.**

- Not measured; there was no build to package.
- Signing adds a few KB per file: an Authenticode signature, or an embedded code signature on macOS.
- Containers (zip, dmg, MSIX) compress the ~20 MiB exe. MSIX and MSI add a manifest and a few assets.
- A macOS **universal** binary (arm64 + x86_64) is about twice the size of a single-architecture one.

## Sources

- Apple: [Enrollment](https://developer.apple.com/support/enrollment/) · [Developer ID](https://developer.apple.com/developer-id/) · [Notarizing macOS software](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution) · [Customizing the notarization workflow](https://developer.apple.com/documentation/security/customizing-the-notarization-workflow) · [Gatekeeper changes in Sequoia (2024-08-06)](https://developer.apple.com/news/?id=saqachfa) · [Safely open apps (2026-05-27)](https://support.apple.com/en-us/102445) · [Embedding a helper tool (ad-hoc signing on Apple silicon)](https://developer.apple.com/documentation/xcode/embedding-a-helper-tool-in-a-sandboxed-app)
- rcodesign: [overview](https://gregoryszorc.com/docs/apple-codesign/main/apple_codesign.html) · [signing](https://gregoryszorc.com/docs/apple-codesign/main/apple_codesign_rcodesign_signing.html) · [getting started](https://gregoryszorc.com/docs/apple-codesign/main/apple_codesign_getting_started.html) · [releases](https://github.com/indygreg/apple-platform-rs/releases)
- Microsoft: [Artifact Signing quickstart (2026-05-21)](https://learn.microsoft.com/en-us/azure/artifact-signing/quickstart) · [FAQ (2026-11-17)](https://learn.microsoft.com/en-us/azure/artifact-signing/faq) · [Certificate management (2026-09-30)](https://learn.microsoft.com/en-us/azure/artifact-signing/concept-certificate-management) · [Signing integrations (2026-05-14)](https://learn.microsoft.com/en-us/azure/artifact-signing/how-to-signing-integrations) · [Pricing](https://azure.microsoft.com/en-us/pricing/details/artifact-signing/) · [Azure Retail Prices API](https://prices.azure.com/api/retail/prices) · [SmartScreen reputation (2026-05-04)](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation) · [AppUserModelIDs](https://learn.microsoft.com/en-us/windows/win32/shell/appids) · [Packaging with external location (2026-10-03)](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/grant-identity-to-nonpackaged-apps) · [Store MSI/EXE requirements](https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/msi/app-package-requirements) · [Store developer account (2026-10-29)](https://learn.microsoft.com/en-us/windows/apps/publish/partner-center/open-a-developer-account) · [winget manifest](https://learn.microsoft.com/en-us/windows/package-manager/package/manifest)
- CA/Browser Forum: [Ballot CSC-31, 460-day maximum (2025-11-17)](https://cabforum.org/2025/11/17/ballot-csc-31-maximum-validity-reduction)
- CAs: [Certum Open Source Code Signing in the Cloud](https://shop.certum.eu/open-source-code-signing-on-simplysign.html) · [Certum Open Source set](https://shop.certum.eu/open-source-code-signing.html) · [SSL.com code signing](https://www.ssl.com/certificates/code-signing/buy/)

## Open questions for #16

- Does an Australian sole trader (ABN) pass Artifact Signing *organisation* validation? Answering this means trying it; the documentation doesn't say.
- Is a registry-only AUMID enough for the media flyout's name and icon? This needs a prototype on Windows 11.
- Can Certum SimplySign or SSL.com eSigner sign unattended from GitHub Actions, and at what eSigner price?
- Is a self-created Start-menu shortcut acceptable in Portable mode, given it writes outside `Rejive-data`?
