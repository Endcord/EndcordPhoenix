"## Phoenix \(.channel) \(.version) · \(.kind // "Linux x86-64")",
"",
"Build fingerprint: `\(.fingerprint)`",
"\([.checks[] | select(.result | has("Ok"))] | length)/\(.checks | length) checks passed.",
"",
"| Check | Result | Impact | Details |",
"| --- | --- | --- | --- |",
(.checks[] | [
  .name,
  (if .result.Ok then "PASS" else "FAIL" end),
  (if .result.Err then .feature else "" end),
  (.result.Ok // .result.Err)
] | map(gsub("\\|"; "\\|") | gsub("\n"; " ")) | "| \(join(" | ")) |")
