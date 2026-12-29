// Match the public release assets, independently of the version being built.
const version = '0.5.4';
const base = `https://github.com/Wutpeach/Ameow/releases/download/v${version}`;

export const downloads = {
  installer: `${base}/Ameow_${version}_windows_x64_installer.exe`,
  portable: `${base}/Ameow-${version}-windows-x64-portable.zip`,
  mac: `${base}/Ameow-${version}-macos-arm64.zip`,
  aria2Source: `${base}/Ameow-${version}-macos-arm64-aria2-source.tar.gz`,
};
