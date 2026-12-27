# Live Microsoft Fabric Benchmark Harness

Run `bench/live_bench.py` against any live Microsoft Fabric workspace (Linux, macOS, or Windows) to compare serial Power BI REST calls against `open-fabric-ontology` (cold and warm) on your own capacity.

## Usage

```bash
# Works with either a prebuilt binary on PATH or a local cargo build --release:
python3 bench/live_bench.py --workspace "Your Workspace Name"
```

## What It Measures

1. **Cross-workspace discovery:** Serial `INFO.VIEW.*` REST calls vs single-call fused `INFO.VIEW.*` cold sync (`-75%` API calls) and `< 2 ms` warm SQLite FTS5 search.
2. **Same-grain DAX query fusion:** Multiple measures executed serially vs fused into one HTTP call (`fused_calls_saved`) and warm cache hits.
3. **Single-shot parallel `explain`:** Top-driver and secondary-dimension attribution in one MCP call (cold vs warm).
4. **Pre-flight safety:** Typo rejection and illegal non-additive ratio `SUM`/`SUMX` blocking with zero wasted Fabric HTTP round-trips.
