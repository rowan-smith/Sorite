# SQL Server 2022 showplan fixtures

Genuine showplan XML captured on 2026-12-16 from a temporary SQL Server
Developer Edition container. Ordinary CI reads these files only; it never
starts SQL Server.

- Server: Microsoft SQL Server 2022 (RTM-CU28-GDR) (KB5133578) 16.0.4335.5,
  Developer Edition, showplan schema 1.564, cardinality model 160.
- Image: `mcr.microsoft.com/mssql/server:2022-CU28-GDR1-ubuntu-22.04`, digest
  `sha256:aa8b3d8c1fcfbc2613c30c9f47df4cdb83cca7d1af3793809be23d9268dc8aff`.
- Data: synthetic only, generated from row numbers by [`schema.sql`](schema.sql)
  (50,000 customers, 5,000 products, 600,000 orders, 1,800,000 order lines).
- Queries: [`queries/`](queries/), one file per fixture pair.

| Fixture | Shows |
| --- | --- |
| `join-aggregate` | four-table join, hash joins, clustered index scans, hash aggregate, sort, a parallel plan at degree 4 with batch mode operators, two missing index suggestions |
| `seek-lookup` | nonclustered index seek, key lookup (clustered index seek once per row) under nested loops, sort |
| `missing-index` | clustered index scan with a residual predicate, stream aggregate, a missing index suggestion |
| `sort-spill` | batch mode sort spilling to tempdb (`MAX_GRANT_PERCENT = 0`), window aggregate, memory grant warning |

Each has an `.estimated.sqlplan` (`SET SHOWPLAN_XML ON`, not executed) and an
`.actual.sqlplan` (`SET STATISTICS XML ON`, executed once after one warm-up
run). Timings are from a 4-core cloud container and are not benchmarks.

## Capture procedure

1. Start the container with no network (`--network none`), so nothing listens
   outside it, and with bounds: `--cpus 4 --memory 4g --memory-swap 4g
   --pids-limit 512 --security-opt no-new-privileges`, not privileged and with
   no host mounts. Environment: `ACCEPT_EULA=Y`, `MSSQL_PID=Developer`,
   `MSSQL_MEMORY_LIMIT_MB=3072` and a random `MSSQL_SA_PASSWORD` generated for
   the run, kept in a mode 600 file outside the repository and never printed.
2. Run `schema.sql`, then each query through `sqlcmd` inside the container
   (`docker exec ... /opt/mssql-tools18/bin/sqlcmd -S 127.0.0.1 -C -y 0`),
   once plainly, once under `SET SHOWPLAN_XML ON` and once under
   `SET STATISTICS XML ON`, keeping the single `<ShowPlanXML>` document each
   produced, unmodified.
3. Remove the container, the image and the password file.

Missing index suggestions in these plans are SQL Server's own advisory
output. Sorite shows them as advisory and never creates an index.
