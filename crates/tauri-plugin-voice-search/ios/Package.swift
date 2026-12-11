// swift-tools-version:5.3
// SPDX-License-Identifier: MIT

import PackageDescription

let package = Package(
  name: "tauri-plugin-voice-search",
  platforms: [
    .iOS(.v13),
  ],
  products: [
    .library(
      name: "tauri-plugin-voice-search",
      type: .static,
      targets: ["tauri-plugin-voice-search"])
  ],
  dependencies: [
    .package(name: "Tauri", path: "../.tauri/tauri-api")
  ],
  targets: [
    .target(
      name: "tauri-plugin-voice-search",
      dependencies: [
        .byName(name: "Tauri")
      ],
      path: "Sources")
  ]
)
