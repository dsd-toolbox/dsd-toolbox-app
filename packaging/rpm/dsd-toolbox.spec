# Repackages the prebuilt release binaries in packaging/stage (see packaging/stage.sh).
%global debug_package %{nil}
%global __strip /bin/true
%global appid org.dsdtoolbox.DsdToolbox

Name:           dsd-toolbox
Version:        %{pkgversion}
Release:        1%{?dist}
Summary:        Measure, convert and upsample DSD audio, extract SACD and PS3 images
License:        GPL-3.0-or-later
URL:            https://github.com/dsd-toolbox/dsd-toolbox-app
ExclusiveArch:  x86_64 aarch64
BuildRequires:  desktop-file-utils
BuildRequires:  libappstream-glib
Requires:       dsd-toolbox-tui = %{version}-%{release}
Requires:       webkit2gtk4.1
Requires:       gtk3
Requires:       hicolor-icon-theme

%description
DSD Toolbox is one application for working with DSD audio: measure files,
convert between formats, upsample, and extract SACD and PS3 disc images.
This package contains the graphical application.

%package tui
Summary:        Terminal version of DSD Toolbox

%description tui
Terminal version of DSD Toolbox (dsd-toolbox-tui), statically linked.

%prep

%build

%install
install -Dm755 %{stagedir}/bin/dsd-toolbox-tauri %{buildroot}%{_bindir}/dsd-toolbox-tauri
install -Dm755 %{stagedir}/bin/dsd-toolbox-tui %{buildroot}%{_bindir}/dsd-toolbox-tui
install -Dm644 %{datadir_src}/%{appid}.desktop %{buildroot}%{_datadir}/applications/%{appid}.desktop
install -Dm644 %{datadir_src}/%{appid}.png %{buildroot}%{_datadir}/icons/hicolor/256x256/apps/%{appid}.png
install -Dm644 %{datadir_src}/%{appid}.metainfo.xml %{buildroot}%{_metainfodir}/%{appid}.metainfo.xml

%check
desktop-file-validate %{buildroot}%{_datadir}/applications/%{appid}.desktop
appstream-util validate-relax --nonet %{buildroot}%{_metainfodir}/%{appid}.metainfo.xml

%files
%{_bindir}/dsd-toolbox-tauri
%{_datadir}/applications/%{appid}.desktop
%{_datadir}/icons/hicolor/256x256/apps/%{appid}.png
%{_metainfodir}/%{appid}.metainfo.xml

%files tui
%{_bindir}/dsd-toolbox-tui

%changelog
* Sat Dec 19 2026 aclater <105859+aclater@users.noreply.github.com> - %{version}-1
- Initial package
