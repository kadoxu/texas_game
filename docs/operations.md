# Production Operations

## Required Runtime Variables

Set these through the process manager or secret manager. Do not commit the values:

```text
DATABASE_URL=postgres://...
ADMIN_TOKEN=<long-random-value>
BIND_ADDR=127.0.0.1:8000
CORS_ORIGINS=https://your-frontend.example
```

Keep PostgreSQL private. Put the Rust service behind an HTTPS reverse proxy and expose only the frontend/reverse-proxy port.

## PostgreSQL Backup

The backup script uses `pg_dump` and reads connection values from environment variables. It does not print the password:

```powershell
$env:PGHOST="127.0.0.1"
$env:PGPORT="5432"
$env:PGUSER="texas_user"
$env:PGDATABASE="texas_holdem"
$env:PGPASSWORD="<app-password>"
powershell -ExecutionPolicy Bypass -File .\scripts\backup_postgres.ps1 -OutputDirectory .\backups
```

Store the generated custom-format dump outside the application directory and encrypt it at rest. Keep at least one copy on a separate machine or storage provider.

## Restore Drill

Restore only into a separate empty staging database. Never use the production database for a restore drill:

```powershell
pg_restore --host 127.0.0.1 --port 5432 --username postgres `
  --dbname texas_holdem_restore --clean --if-exists .\backups\texas_holdem-YYYYMMDD-HHMMSS.dump
```

After restore, start the backend with the staging `DATABASE_URL` and verify `/api/health`, registration, login, `/api/me`, table creation, ledger writes, and hand settlement.

## Monitoring Minimum

Monitor:

- `GET /api/health` availability and latency
- backend process restarts and error logs
- PostgreSQL connection failures and disk usage
- WebSocket disconnect rate

## Health and Metrics

- `/api/health/live` only checks whether the process can answer.
- `/api/health/ready` checks that PostgreSQL is reachable and returns `503` when the service should not receive traffic.
- `/api/metrics` exposes Prometheus text metrics for request totals, error totals, request duration, table count, and WebSocket connection count.
- `scripts/monitor_check.ps1` checks all three endpoints and can be run by a scheduler or monitoring agent.

## Alerts

At minimum, alert when liveness fails twice in five minutes, readiness returns `503` twice in five minutes, HTTP errors exceed 5% for five minutes, or the latest backup is older than 24 hours. The alert receiver can be a server monitoring tool, email, or webhook; the application does not send credentials or tokens in alerts.

## Restore Drill

Run `scripts/backup_postgres.ps1 -RetentionDays 14` with the application database environment variables, then run `scripts/restore_postgres_verify.ps1 -BackupFile <dump-file>` against a PostgreSQL instance. The backup script removes only old dump files in its explicitly named output directory. The restore script creates and drops only its explicitly named temporary restore database.

The application database role should not be granted `CREATEDB` in production. A database administrator or a dedicated restore role must run the restore drill. A failed restore caused by insufficient permissions is not evidence that the backup is restorable.

## Production Safety Checklist

- Set `DATABASE_URL`, `ADMIN_TOKEN`, `BIND_ADDR`, and `CORS_ORIGINS` through a secret manager or protected service environment.
- Keep `BIND_ADDR` on loopback or a private network and terminate HTTPS at a trusted reverse proxy.
- Use a strong, rotated database application password and administrator token; never place either in source control or logs.
- Grant the application database role only the permissions needed by migrations and runtime; use a separate administrator role for restore drills.
- Keep backup files outside the web root with restricted filesystem permissions and an explicit retention policy.
- Configure an external monitor to call `/api/health/live`, `/api/health/ready`, and `/api/metrics`.
- Schedule `scripts/alert_check.ps1` after setting its service URL and backup directory; forward a non-zero exit code to the external alert receiver.
- Do not enable real-money, token, or withdrawal features until jurisdiction-specific legal and compliance review is complete.
- failed recharge/withdraw requests
- ledger balance and settlement conservation errors

Backups, restore drills, rate limiting, alert routing, and HTTPS termination must be verified in the deployment environment before public operation.
