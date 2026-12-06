//! Pinned fixture metadata. Archive and DESCRIPTION bytes are read from disk.

// Columns: file, SHA-256, archive object key, DESCRIPTION object key.
pub const SOURCES: &[(&str, &str, &str, &str)] = &[
    // Release: https://github.com/finccam/sentry-sdk-r/releases/download/v0.1.1/sentry.sdk_0.1.1.tar.gz
    // Size: 24933 bytes.
    (
        "sentry.sdk_0.1.1.tar.gz",
        "3d09edce31a8a5a692a18b0582870416bc24d9c79265deb5a1f799981a9d365f",
        "packages/source/sentry.sdk/0.1.1/sentry.sdk_0.1.1.tar.gz",
        "packages/source/sentry.sdk/0.1.1/DESCRIPTION",
    ),
    // Release: https://github.com/finccam/iso-currencies-r/releases/download/v0.1.0/isocurrencies_0.1.0.tar.gz
    // Size: 7655 bytes.
    (
        "isocurrencies_0.1.0.tar.gz",
        "5b657a2ffe99e4306ae92b5e85be69992bc04d5ce397ee7723b37a4f3110bb84",
        "packages/source/isocurrencies/0.1.0/isocurrencies_0.1.0.tar.gz",
        "packages/source/isocurrencies/0.1.0/DESCRIPTION",
    ),
    // Release: https://github.com/finccam/azure-identity-r/releases/download/v1.1.0/azidentity_1.1.0.tar.gz
    // Size: 22847879 bytes.
    (
        "azidentity_1.1.0.tar.gz",
        "cfaf3e68b36d8abc3f69ef913b3b6cb6d0846cb765c98160c0558800881b45ae",
        "packages/source/azidentity/1.1.0/azidentity_1.1.0.tar.gz",
        "packages/source/azidentity/1.1.0/DESCRIPTION",
    ),
    // Release: https://github.com/finccam/azure-identity-r/releases/download/v1.2.0/azidentity_1.2.0.tar.gz
    // Size: 22848635 bytes.
    (
        "azidentity_1.2.0.tar.gz",
        "e3417e0169036965a61e857a47e88576abceab7b75b65e8ec12c9299402a6fc3",
        "packages/source/azidentity/1.2.0/azidentity_1.2.0.tar.gz",
        "packages/source/azidentity/1.2.0/DESCRIPTION",
    ),
];

// Columns: file, archive SHA-256, DESCRIPTION SHA-256, archive object key,
// HTTP contribution path, index object prefix.
pub const BINARIES: &[(&str, &str, &str, &str, &str, &str)] = &[
    // Release: https://github.com/finccam/sentry-sdk-r/releases/download/v0.1.1/binary-macos-arm64-4.5.2.zip
    // Bundle SHA-256: b5bb5deebe874f06de34ba1456990b91827ab945eec8a413ebbd806f53369e9d
    // Entry: sentry.sdk_0.1.1.tgz (3645200 bytes).
    // Built: R 4.5.2; aarch64-apple-darwin20; 2026-11-26 16:10:45 UTC; unix
    (
        "binary/macos-big-sur-arm64/4.5/sentry.sdk_0.1.1.tgz",
        "702bff301cd0e53073baaea6a782d6b7906161303a82c7b288c9f0fb1f6b5628",
        "edc6c878a59e374a36fed85d289074223e54af5b405e27c2280a31fd8b137031",
        "packages/binary/macos-big-sur-arm64/4.5/sentry.sdk/0.1.1/sentry.sdk_0.1.1.tgz",
        "/bin/macosx/big-sur-arm64/contrib/4.5",
        "indexes/binary/macos-big-sur-arm64/4.5",
    ),
    // Release: https://github.com/finccam/sentry-sdk-r/releases/download/v0.1.1/binary-ubuntu-24.04-x86_64-4.5.2.zip
    // Bundle SHA-256: 11740d45c8042241bafac6c5750463062a79090f289238ab2c5cfc9255da5407
    // Entry: sentry.sdk_0.1.1_R_x86_64-pc-linux-gnu.tar.gz (5482766 bytes).
    // Built: R 4.5.2; x86_64-pc-linux-gnu; 2026-11-26 16:11:59 UTC; unix
    (
        "binary/linux-ubuntu-24.04-x86_64/4.5/sentry.sdk_0.1.1_R_x86_64-pc-linux-gnu.tar.gz",
        "087ab51d9390c18cada142ca8367f3f5f95c8ef659a97d51ad742c5df996a63e",
        "cdd485dcf74f47d977a0cab4e04848e072668ca9eb85147de99ddb544aa334de",
        "packages/binary/linux-ubuntu-24.04-x86_64/4.5/sentry.sdk/0.1.1/sentry.sdk_0.1.1_R_x86_64-pc-linux-gnu.tar.gz",
        "/bin/linux/ubuntu-24.04-x86_64/4.5/src/contrib",
        "indexes/binary/linux-ubuntu-24.04-x86_64/4.5",
    ),
    // Release: https://github.com/finccam/sentry-sdk-r/releases/download/v0.1.1/binary-windows-x86_64-4.5.2.zip
    // Bundle SHA-256: 3e0f56c71bf64417f3022d3182e035eaf4abfd9fc7986e88053f981b0bc13e8c
    // Entry: sentry.sdk_0.1.1.zip (3251272 bytes).
    // Built: R 4.5.2; x86_64-w64-mingw32; 2026-11-26 16:10:35 UTC; windows
    (
        "binary/windows-x86_64/4.5/sentry.sdk_0.1.1.zip",
        "2bae267055fe3346966236e0b4b673a99fcd60a50967c9be3bdf5f210fddb5cb",
        "df965acf0a50ae0278296529a24a36b596b52a9079aad25bd7f13ede54936db5",
        "packages/binary/windows-x86_64/4.5/sentry.sdk/0.1.1/sentry.sdk_0.1.1.zip",
        "/bin/windows/contrib/4.5",
        "indexes/binary/windows-x86_64/4.5",
    ),
    // Release: https://github.com/finccam/azure-identity-r/releases/download/v1.1.0/binary-macos-arm64-oldrel-1.zip
    // Bundle SHA-256: 6bb562666d34d46a4cb49b0d0ac1d6d45f57bb16b4d27d2e0c7ba68f7ddc5d53
    // Entry: azidentity_1.1.0.tgz (4008037 bytes).
    // Built: R 4.5.3; aarch64-apple-darwin20; 2026-09-21 15:00:44 UTC; unix
    (
        "binary/macos-big-sur-arm64/4.5/azidentity_1.1.0.tgz",
        "af8fdf12e404d4e9d04ed4408c46cff49bf06d9ea9ac3631651538516d5191b5",
        "5f2903f12ea9d79a738816270d77ec2d612a13c8256dfaaa78c75c356fbc9488",
        "packages/binary/macos-big-sur-arm64/4.5/azidentity/1.1.0/azidentity_1.1.0.tgz",
        "/bin/macosx/big-sur-arm64/contrib/4.5",
        "indexes/binary/macos-big-sur-arm64/4.5",
    ),
    // Release: https://github.com/finccam/azure-identity-r/releases/download/v1.1.0/binary-macos-arm64-release.zip
    // Bundle SHA-256: 702ed9465eb1a477b326ff109f3b9d7992208ba736cc560de93a8de160a56432
    // Entry: azidentity_1.1.0.tgz (4013569 bytes).
    // Built: R 4.6.1; aarch64-apple-darwin23; 2026-09-21 15:00:50 UTC; unix
    (
        "binary/macos-sonoma-arm64/4.6/azidentity_1.1.0.tgz",
        "689b99398374f05b55fadba81b63a85ed3f9e2707a5b37f5e3daa903f2062cea",
        "064632cebaaa2974981c87cd57e6027abd3f94307aa91f023f303cb20ea2303f",
        "packages/binary/macos-sonoma-arm64/4.6/azidentity/1.1.0/azidentity_1.1.0.tgz",
        "/bin/macosx/sonoma-arm64/contrib/4.6",
        "indexes/binary/macos-sonoma-arm64/4.6",
    ),
    // Release: https://github.com/finccam/azure-identity-r/releases/download/v1.1.0/binary-macos-x86_64-oldrel-1.zip
    // Bundle SHA-256: d1866b51328b18c25035f20ed069d3d555a25022c78096ee3c058ea3f16266fd
    // Entry: azidentity_1.1.0.tgz (4200324 bytes).
    // Built: R 4.5.3; x86_64-apple-darwin20; 2026-09-21 15:01:47 UTC; unix
    (
        "binary/macos-big-sur-x86_64/4.5/azidentity_1.1.0.tgz",
        "b0ff08b34c6f555ca4d5815a0b5cf079e91a22e4e4103b04a1206c6eaa4d5e4d",
        "c287fdbcde99ab9df0faa7cc20b2458ce05637d162cc42d9b81fe08d93ab1162",
        "packages/binary/macos-big-sur-x86_64/4.5/azidentity/1.1.0/azidentity_1.1.0.tgz",
        "/bin/macosx/big-sur-x86_64/contrib/4.5",
        "indexes/binary/macos-big-sur-x86_64/4.5",
    ),
    // Release: https://github.com/finccam/azure-identity-r/releases/download/v1.1.0/binary-macos-x86_64-release.zip
    // Bundle SHA-256: 9b05259cd8699e60c14a48e3c2b3131a8d652f38703f98f082140dac8667cabf
    // Entry: azidentity_1.1.0.tgz (4203817 bytes).
    // Built: R 4.6.1; x86_64-apple-darwin20; 2026-09-21 15:02:13 UTC; unix
    (
        "binary/macos-big-sur-x86_64/4.6/azidentity_1.1.0.tgz",
        "4a0858dbf3b2743f7cbb95a45418e1699cee252f8335a82bcadd238bfbe2550d",
        "39ecb472be1148fa44b19ec174510470e73ada74632bac1932f0ae9299e3f6b8",
        "packages/binary/macos-big-sur-x86_64/4.6/azidentity/1.1.0/azidentity_1.1.0.tgz",
        "/bin/macosx/big-sur-x86_64/contrib/4.6",
        "indexes/binary/macos-big-sur-x86_64/4.6",
    ),
    // Release: https://github.com/finccam/azure-identity-r/releases/download/v1.1.0/binary-ubuntu-24.04-x86_64-oldrel-1.zip
    // Bundle SHA-256: 7dd02c94cdbd150519154eadb02068dbb392724d5c9835d87f2452ddce6a38c2
    // Entry: azidentity_1.1.0_R_x86_64-pc-linux-gnu.tar.gz (5374901 bytes).
    // Built: R 4.5.3; x86_64-pc-linux-gnu; 2026-09-21 15:00:59 UTC; unix
    (
        "binary/linux-ubuntu-24.04-x86_64/4.5/azidentity_1.1.0_R_x86_64-pc-linux-gnu.tar.gz",
        "40ce204f134a0e1fc39c43536d752ec5e9c30f696496c866938c808e9d642988",
        "a9d7e2b7c22e3037f7f7670abdc357af058dde8fa8e6676f6bd7cc74145af45b",
        "packages/binary/linux-ubuntu-24.04-x86_64/4.5/azidentity/1.1.0/azidentity_1.1.0_R_x86_64-pc-linux-gnu.tar.gz",
        "/bin/linux/ubuntu-24.04-x86_64/4.5/src/contrib",
        "indexes/binary/linux-ubuntu-24.04-x86_64/4.5",
    ),
    // Release: https://github.com/finccam/azure-identity-r/releases/download/v1.1.0/binary-ubuntu-24.04-x86_64-release.zip
    // Bundle SHA-256: a8c4c2093528d05ed415baa22386533a707ba91555b0ec42b2b8274ce8925402
    // Entry: azidentity_1.1.0_R_x86_64-pc-linux-gnu.tar.gz (5377174 bytes).
    // Built: R 4.6.1; x86_64-pc-linux-gnu; 2026-09-21 15:01:23 UTC; unix
    (
        "binary/linux-ubuntu-24.04-x86_64/4.6/azidentity_1.1.0_R_x86_64-pc-linux-gnu.tar.gz",
        "e197e92d93883120944889a52aa68a0bec0157270b097a488e6db73e6db4e00c",
        "4db225cad7b04cfa95e7c2f6658a6c174165d4045f221e1eff7d434025c2d2d9",
        "packages/binary/linux-ubuntu-24.04-x86_64/4.6/azidentity/1.1.0/azidentity_1.1.0_R_x86_64-pc-linux-gnu.tar.gz",
        "/bin/linux/ubuntu-24.04-x86_64/4.6/src/contrib",
        "indexes/binary/linux-ubuntu-24.04-x86_64/4.6",
    ),
    // Release: https://github.com/finccam/azure-identity-r/releases/download/v1.1.0/binary-windows-x86_64-oldrel-1.zip
    // Bundle SHA-256: 74fb06943e439475f3f270ad54736c9ba83f92e6444241e066a314854aa872fb
    // Entry: azidentity_1.1.0.zip (3182021 bytes).
    // Built: R 4.5.3; x86_64-w64-mingw32; 2026-09-21 15:00:58 UTC; windows
    (
        "binary/windows-x86_64/4.5/azidentity_1.1.0.zip",
        "2ec607327cbb6601d8e009caf1b11a6c72613163048ff9972a868eb2d4b2f0cf",
        "a9f7d5efd932aa241c6b6a03334fe0d4e37097ecf616b465bce30b5704d8fa8d",
        "packages/binary/windows-x86_64/4.5/azidentity/1.1.0/azidentity_1.1.0.zip",
        "/bin/windows/contrib/4.5",
        "indexes/binary/windows-x86_64/4.5",
    ),
    // Release: https://github.com/finccam/azure-identity-r/releases/download/v1.1.0/binary-windows-x86_64-release.zip
    // Bundle SHA-256: 1dc149c2508ba11920360dcbf21fa7adaccb2754e8356f92702d2a4af076cde6
    // Entry: azidentity_1.1.0.zip (3183692 bytes).
    // Built: R 4.6.1; x86_64-w64-mingw32; 2026-09-21 15:00:53 UTC; windows
    (
        "binary/windows-x86_64/4.6/azidentity_1.1.0.zip",
        "280611e4605eb69115df09234971f687e20ee2234bf167b0430f5e0b50a8ecb7",
        "8f3f53bb690b9863419235f151e897d0f0b90063388b86775651cd4d04383467",
        "packages/binary/windows-x86_64/4.6/azidentity/1.1.0/azidentity_1.1.0.zip",
        "/bin/windows/contrib/4.6",
        "indexes/binary/windows-x86_64/4.6",
    ),
    // Release: https://github.com/finccam/azure-identity-r/releases/download/v1.2.0/binary-macos-arm64-oldrel-1.zip
    // Bundle SHA-256: 26b48c22c8505594f5b319b0009e6b121b9b71397077390311c14f1a0b8ab8e0
    // Entry: azidentity_1.2.0.tgz (4013884 bytes).
    // Built: R 4.5.3; aarch64-apple-darwin20; 2026-09-29 12:48:03 UTC; unix
    (
        "binary/macos-big-sur-arm64/4.5/azidentity_1.2.0.tgz",
        "09be018501008ef79601aa0d07bd9e0d6c133cb1db68d8a1c05f453eef221a73",
        "0e124b57a852bfd0c3793e97d589e7a55e88e3146657b50112afea226311e01b",
        "packages/binary/macos-big-sur-arm64/4.5/azidentity/1.2.0/azidentity_1.2.0.tgz",
        "/bin/macosx/big-sur-arm64/contrib/4.5",
        "indexes/binary/macos-big-sur-arm64/4.5",
    ),
    // Release: https://github.com/finccam/azure-identity-r/releases/download/v1.2.0/binary-macos-arm64-release.zip
    // Bundle SHA-256: 19ef29d4d452419c5e6280692318e8a19cd068490c6da272864b549ae15d5b51
    // Entry: azidentity_1.2.0.tgz (4018569 bytes).
    // Built: R 4.6.1; aarch64-apple-darwin23; 2026-09-29 12:47:56 UTC; unix
    (
        "binary/macos-sonoma-arm64/4.6/azidentity_1.2.0.tgz",
        "27b839a317a4dd3a7e76a8f86026961d71a5989d7f02cffe644e32fbf150d3df",
        "fcece62a1c6c3d7e185cde5328e6ebd19f50a429c7de717db0cbaec8c168604f",
        "packages/binary/macos-sonoma-arm64/4.6/azidentity/1.2.0/azidentity_1.2.0.tgz",
        "/bin/macosx/sonoma-arm64/contrib/4.6",
        "indexes/binary/macos-sonoma-arm64/4.6",
    ),
    // Release: https://github.com/finccam/azure-identity-r/releases/download/v1.2.0/binary-ubuntu-24.04-x86_64-oldrel-1.zip
    // Bundle SHA-256: 148b2fead9a4f9f0b01221d2b483aa2ab6564c286b3b82bdbc8d82cefe6270a8
    // Entry: azidentity_1.2.0_R_x86_64-pc-linux-gnu.tar.gz (5377451 bytes).
    // Built: R 4.5.3; x86_64-pc-linux-gnu; 2026-09-29 12:47:45 UTC; unix
    (
        "binary/linux-ubuntu-24.04-x86_64/4.5/azidentity_1.2.0_R_x86_64-pc-linux-gnu.tar.gz",
        "fd7a7a8d58539a0e227a49526cc7c166e5fdde00dc12342bddcbf85bebf19604",
        "6fdfdcc748f71108f232b37b0d4a88f16a9a82eb71828bd289c9571e088ccc9e",
        "packages/binary/linux-ubuntu-24.04-x86_64/4.5/azidentity/1.2.0/azidentity_1.2.0_R_x86_64-pc-linux-gnu.tar.gz",
        "/bin/linux/ubuntu-24.04-x86_64/4.5/src/contrib",
        "indexes/binary/linux-ubuntu-24.04-x86_64/4.5",
    ),
    // Release: https://github.com/finccam/azure-identity-r/releases/download/v1.2.0/binary-ubuntu-24.04-x86_64-release.zip
    // Bundle SHA-256: 528bf2dc3aa758fee033e320876f27365ca95f73f1aeeea3b0d12721688f0250
    // Entry: azidentity_1.2.0_R_x86_64-pc-linux-gnu.tar.gz (5379573 bytes).
    // Built: R 4.6.1; x86_64-pc-linux-gnu; 2026-09-29 12:47:59 UTC; unix
    (
        "binary/linux-ubuntu-24.04-x86_64/4.6/azidentity_1.2.0_R_x86_64-pc-linux-gnu.tar.gz",
        "10df8ee221b1a615f3dab977da5bb079ea3bf43a9ab52eb78223bc94639ea7f7",
        "bf091e63158e629d3c1f728f77e5c235f10db657ba724f47022d5d211b614353",
        "packages/binary/linux-ubuntu-24.04-x86_64/4.6/azidentity/1.2.0/azidentity_1.2.0_R_x86_64-pc-linux-gnu.tar.gz",
        "/bin/linux/ubuntu-24.04-x86_64/4.6/src/contrib",
        "indexes/binary/linux-ubuntu-24.04-x86_64/4.6",
    ),
    // Release: https://github.com/finccam/azure-identity-r/releases/download/v1.2.0/binary-windows-x86_64-oldrel-1.zip
    // Bundle SHA-256: 16ff931615b267ec3f45a776c7f29b111e0ec19087c560c7176253a5fe99cc51
    // Entry: azidentity_1.2.0.zip (3186291 bytes).
    // Built: R 4.5.3; x86_64-w64-mingw32; 2026-09-29 12:48:02 UTC; windows
    (
        "binary/windows-x86_64/4.5/azidentity_1.2.0.zip",
        "b5abb8c90b1749dbb16166db2435cb3f8511476cfe11d4cd59c8b2a4376a1e50",
        "08d049c2f9626890dabbdb8221473029a16147907cc3ac11cc7d195323282d3b",
        "packages/binary/windows-x86_64/4.5/azidentity/1.2.0/azidentity_1.2.0.zip",
        "/bin/windows/contrib/4.5",
        "indexes/binary/windows-x86_64/4.5",
    ),
    // Release: https://github.com/finccam/azure-identity-r/releases/download/v1.2.0/binary-windows-x86_64-release.zip
    // Bundle SHA-256: 19dfd9ee5cd7e77ec0bae1e9e2c64a96be268b703f996007c67413559dc2f17a
    // Entry: azidentity_1.2.0.zip (3188227 bytes).
    // Built: R 4.6.1; x86_64-w64-mingw32; 2026-09-29 12:48:04 UTC; windows
    (
        "binary/windows-x86_64/4.6/azidentity_1.2.0.zip",
        "d708aa5eeb9a2e061ab05dfdda0cbdc145fa6358d2d463dc4530250bd7b7d92f",
        "6e1f19f4ab50778da200ff1931c1cbb73d215abc1b65c758a7be19b1bd5cad43",
        "packages/binary/windows-x86_64/4.6/azidentity/1.2.0/azidentity_1.2.0.zip",
        "/bin/windows/contrib/4.6",
        "indexes/binary/windows-x86_64/4.6",
    ),
];
