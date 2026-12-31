// Match the public release assets, independently of the version being built.
const version = '0.6.1';
const base = `https://github.com/Wutpeach/Ameow/releases/download/v${version}`;

export const downloads = {
  offlineIndex: `${base}/Ameow-${version}-Offline-Sources.md`,
  offlineSource: `${base}/Ameow-${version}-Offline-Source-Materials.zip`,
  msTerms: `${base}/Microsoft-Distributable-Code.txt`,
  installer: `${base}/Ameow_${version}_windows_x64_installer.exe`,
  portable: `${base}/Ameow-${version}-windows-x64-portable.zip`,
  mac: `${base}/Ameow-${version}-macos-arm64.zip`,
  windowsOffline: `${base}/Ameow_${version}_windows_x64_offline_installer.exe`,
  macOffline: `${base}/Ameow_${version}_macos_arm64_offline.zip`,
  aria2Source: `${base}/Ameow-${version}-aria2-source.zip`,
};
