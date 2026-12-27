"## Phoenix \(.channel) \(.version) · \(.kind)",
"",
"Build fingerprint: `\(.fingerprint)`",
"Package source: \(.source)",
"Package SHA-256: `\(.package_sha256)`",
"Executable SHA-256: `\(.executable_sha256)`",
"Checker SHA-256: `\(.checker_sha256)`",
"Checker revision: `\(.checker_revision // "not recorded")`",
"Relocation verification: \(.relocation)",
"\([.checks[] | select(.result | has("Ok"))] | length)/\(.checks | length) checks passed.",
"",
"| Check | Result | Impact | Details |",
"| --- | --- | --- | --- |",
(.checks[] | [
  .name,
  (if .result | has("Ok") then "PASS" else "FAIL" end),
  (if .result | has("Err") then .feature else "" end),
  (.result.Ok // .result.Err)
] | map(gsub("\\|"; "\\|") | gsub("\n"; " ")) | "| \(join(" | ")) |")
