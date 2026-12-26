# TinyIsland Licensing & Commercial Terms

TinyIsland is released under a **Dual-Licensing Model**: the open-source distribution is licensed under **`GPL-3.0-only`**, while commercial licensing options are offered directly by the copyright holder for proprietary, OEM, and commercial distribution use cases.

Copyright (C) 2026 Leefmoer (https://github.com/Leefmoer)

## 1. Dual-Licensing Model (`GPL-3.0-only` + Commercial License)

The TinyIsland source code repository is available under two licensing tracks:

### 1.1 Open-Source License (`GPL-3.0-only`)

- Governed by the GNU General Public License version 3.0 only (see [LICENSE](LICENSE)).
- You may use, study, modify, and redistribute the GPL-licensed source code and derivative works in full compliance with `GPL-3.0-only`.
- Any distributed modification of TinyIsland — or software that integrates / embeds TinyIsland source code — under this track must:
  - release its complete corresponding source code under `GPL-3.0-only`;
  - preserve all copyright and license notices;
  - replace the **TinyIsland** name and all TinyIsland logos / icons with distinct branding if you distribute a modified version as your own product.
- Running the unmodified official `TinyIsland.exe` for personal or internal workplace use is free and does not impose any obligation on you.

### 1.2 Commercial License

A commercial license from the copyright holder is **required** if you wish to:

- distribute modified versions of TinyIsland, or integrate TinyIsland source code into proprietary / closed-source software, without complying with `GPL-3.0-only` source-disclosure obligations;
- pre-install, OEM-bundle, white-label, or commercially distribute TinyIsland in hardware, enterprise software suites, paid bundles, or commercial packages;
- enter into enterprise procurement, customized development, or commercial redistribution agreements;
- ship proprietary add-ons, paid builds, hosted services, or cloud synchronization alongside TinyIsland.

Commercial licensing contact:

- Rights holder: **Leefmoer**
- GitHub: https://github.com/Leefmoer (open an issue or contact via GitHub for commercial licensing inquiries; please include `[TinyIsland Commercial]` in the subject)

## 2. Official Binary Releases

Official prebuilt binaries are the `TinyIsland.exe` / `TinyIsland-v*.zip` packages published by the copyright holder (via GitHub Releases on https://github.com/Leefmoer/TinyIsland or official channels authorized by the copyright holder).

Terms for official binaries:

- **Free Desktop Use**: Both personal users and company / enterprise employees may download, install, and run unmodified official binaries on desktop PCs for daily personal or internal workplace use without per-seat license fees for standard features.
- **Package Manager Indexing**: Reputable package managers (such as `winget`, `Scoop`, and similar catalog tools) are permitted to index and reference the unmodified official download URLs and SHA-256 checksums without bundling or modifying the payload.
- **Prohibited Actions**: You may **not**:
  - repackage, modify, wrap with third-party downloaders, adware, or installers, or mirror modified builds as official TinyIsland packages;
  - resell unmodified or repackaged official binaries for profit on third-party marketplaces or paid download portals without written authorization;
  - present unofficial or modified builds as official TinyIsland releases.

## 3. Branding

The **TinyIsland** name, logos, icons (`assets/icon.ico` and derived artwork), and official promotional imagery remain the exclusive property of the copyright holder. Redistribution of modified versions under `GPL-3.0-only` must replace the TinyIsland name and all TinyIsland logos, icons, and branding assets with distinct branding.

## 4. Third-Party Components

TinyIsland has **no third-party crate dependencies**. It links only against the Windows system libraries and (for GNU toolchain builds) runtime libraries provided by the toolchain. Each third-party runtime component remains governed by its respective license.

## 5. License History & Disclaimer

- **v0.1.0 and later**: Dual-licensed under `GPL-3.0-only` + Commercial License (this document).
- Earlier source snapshots, if any, remain under the license stated in their own LICENSE file at the time of publication.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
