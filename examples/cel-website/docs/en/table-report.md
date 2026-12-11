# OrderedSet and language-level actor performance retest

December 2, 2026. Windows 11, Ryzen 9 7950X with 32 logical processors, Rust 1.100.1 Release, Erlang/OTP 29.0. Values are medians of three separate process runs. Throughput is in millions of rows per second. See the [later Set read breakdown](set-read.md).

## Cel before and after the change

Both versions ran the same workload and parameters in alternating order. Each cell is old / new.

| Workload | Rows | Actors | Insert | Read | Update | Delete | Working-set delta MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| OrderedSet | 1M | 1 | 5.48 / 7.29 | 12.78 / 19.20 | 10.04 / 12.81 | 17.27 / 16.86 | 123.5 / 123.2 |
| OrderedSet | 1M | 8 | 2.92 / 6.55 | 34.12 / 34.72 | 3.71 / 14.92 | 3.46 / 10.02 | 123.6 / 125.2 |
| OrderedSet | 10M | 1 | 4.84 / 7.18 | 11.10 / 19.05 | 8.94 / 13.54 | 15.22 / 15.12 | 1233.6 / 1230.7 |
| OrderedSet | 10M | 8 | 2.74 / 7.30 | 40.84 / 48.64 | 3.56 / 24.53 | 4.18 / 17.09 | 1233.7 / 1248.9 |
| .cer Set | 100k | 1 | 0.103 / 0.106 | 0.062 / 0.064 | 0.087 / 0.090 | 0.106 / 0.110 | 10.8 / 10.9 |
| .cer Set | 100k | 8 | 0.548 / 0.560 | 0.348 / 0.350 | 0.474 / 0.465 | 0.587 / 0.590 | 12.3 / 12.9 |

With 10 million rows and eight actors, native OrderedSet throughput grew 2.66×, 1.19×, 6.89×, and 4.09× for insert, read, update, and delete. Each actor owned a disjoint interval of keys. Writes targeting a common key still serialize.

## Same-host comparison with Erlang ETS

Each cell is Cel / ETS. The comparison ran separately from the before/after results.

| Workload | Rows | Actors | Insert | Read | Update | Delete | Working-set delta MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| OrderedSet | 100k | 1 | 7.28 / 3.72 | 18.81 / 4.31 | 14.64 / 4.49 | 17.92 / 5.38 | 12.5 / 14.0 |
| OrderedSet | 100k | 8 | 7.94 / 6.82 | 34.35 / 13.89 | 13.19 / 8.77 | 11.02 / 7.53 | 12.8 / 14.8 |
| OrderedSet | 1M | 1 | 7.39 / 2.58 | 21.46 / 3.92 | 12.83 / 3.86 | 16.99 / 4.53 | 123.2 / 124.7 |
| OrderedSet | 1M | 8 | 7.55 / 8.00 | 34.71 / 16.72 | 20.35 / 13.73 | 20.37 / 8.63 | 125.2 / 125.4 |
| OrderedSet | 10M | 1 | 7.33 / 1.94 | 19.16 / 3.41 | 13.52 / 3.38 | 15.04 / 3.90 | 1230.7 / 1232.4 |
| OrderedSet | 10M | 8 | 7.38 / 7.43 | 49.38 / 17.55 | 25.29 / 15.01 | 17.54 / 9.26 | 1233.7 / 1233.6 |
| Language-level Set | 100k | 1 | 0.106 / 5.661 | 0.064 / 10.081 | 0.090 / 11.415 | 0.110 / 9.466 | 10.7 / 13.3 |
| Language-level Set | 100k | 8 | 0.562 / 4.509 | 0.359 / 8.202 | 0.472 / 7.990 | 0.582 / 5.989 | 12.9 / 13.5 |

At 10 million rows and eight actors, native OrderedSet was 0.99×, 2.81×, 1.69×, and 1.89× the corresponding ETS throughput. At 100k rows and eight actors, Erlang's language-level Set was 8.0×, 22.9×, 16.9×, and 10.3× Cel's. The native and language measurements have different boundaries.

## Implementation and measurement boundary

OrderedSet partitions B-trees by byte keys. Point operations use a directory read lock and one partition. Splits, clears, and atomic range deletion coordinate on the directory. Equal-length replacement can reuse an unshared value buffer. Existing snapshots remain independent, and record versions continue increasing across deletion and recreation.

Native workers receive one message per phase. Language handlers process up to 64 rows per message with a reply, including codec, VM, and table work. Both verify values and row counts. The working-set figure subtracts the empty-table measurement in the same process. It includes allocator and runtime effects.

The recorded regression run passed 816 tests with two ignored. Coverage included partition boundaries, ranges, prefixes, snapshots, limits, and versioned updates.

## Reproduce

Run PowerShell 7 at the repository root.

```powershell
./tests/performance/ets-comparison-windows.ps1 -OrderedAndActorSet -Counts 100000,1000000,10000000 -Actors 1,8 -ManagedCount 100000 -Trials 3
```

See the [raw data and benchmark hashes](optimization.json.gz), [earlier ETS comparison](README.md), and the [benchmark index](../../../README.md).
