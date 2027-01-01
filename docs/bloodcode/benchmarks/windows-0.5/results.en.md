## Median time

| Operation | OpenCode 2.7.0 | BloodCode 0.5.0 | Speedup |
|:---|---:|---:|---:|
| Server with existing data | 171.82 ms | 25.91 ms | 6.63× |
| First frame | 66.28 ms | 58.52 ms | 1.13× |
| Server reply on window open | 90.70 ms | 89.00 ms | 1.02× |
| Window content ready | 123.14 ms | 119.52 ms | 1.03× |
| CLI startup (--version) | 84.01 ms | 17.12 ms | 4.91× |
| Open terminal and run command | 41.49 ms | 35.80 ms | 1.16× |
| First search in 8,000 files | 374.48 ms | 19.10 ms | 19.61× |
| Repeat search | 1.49 ms | 0.66 ms | 2.26× |
| Server info | 0.73 ms | 0.32 ms | 2.31× |
| Project list | 1.52 ms | 0.57 ms | 2.68× |
| List 500 sessions | 9.79 ms | 4.12 ms | 2.37× |
| Read 80 messages | 3.06 ms | 1.04 ms | 2.93× |
| List 100 files | 1.72 ms | 0.71 ms | 2.44× |
| Single request | 28.22 ms | 14.30 ms | 1.97× |
| 4 concurrent requests | 62.87 ms | 13.51 ms | 4.65× |
| 8 concurrent requests | 118.92 ms | 12.99 ms | 9.15× |

## 95th percentile

| Operation | OpenCode 2.7.0 | BloodCode 0.5.0 | Speedup |
|:---|---:|---:|---:|
| Server with existing data | 194.79 ms | 36.39 ms | 5.35× |
| First frame | 87.88 ms | 72.17 ms | 1.22× |
| Server reply on window open | 115.49 ms | 99.24 ms | 1.16× |
| Window content ready | 149.80 ms | 129.47 ms | 1.16× |
| CLI startup (--version) | 106.87 ms | 18.69 ms | 5.72× |
| Open terminal and run command | 77.64 ms | 42.26 ms | 1.84× |
| First search in 8,000 files | 424.24 ms | 21.02 ms | 20.18× |
| Repeat search | 2.10 ms | 0.97 ms | 2.17× |
| Server info | 1.36 ms | 0.49 ms | 2.79× |
| Project list | 2.22 ms | 0.63 ms | 3.50× |
| List 500 sessions | 14.12 ms | 4.51 ms | 3.13× |
| Read 80 messages | 7.89 ms | 1.22 ms | 6.48× |
| List 100 files | 6.73 ms | 0.78 ms | 8.59× |
| Single request | 38.10 ms | 15.14 ms | 2.52× |
| 4 concurrent requests | 74.59 ms | 29.01 ms | 2.57× |
| 8 concurrent requests | 158.11 ms | 28.44 ms | 5.56× |

## One observation per server

| Operation | OpenCode 2.7.0 | BloodCode 0.5.0 | OC / BC |
|:---|---:|---:|---:|
| First launch with empty data | 205.16 ms | 46.72 ms | 4.39× |
| CPU time for read tests | 328.13 ms | 125.00 ms | 2.63× |
| CPU time for chat tests | 6750.00 ms | 359.38 ms | 18.78× |
| Working set after reads | 298.60 MiB | 15.07 MiB | 19.82× |
| Peak through read tests | 333.14 MiB | 17.54 MiB | 18.99× |
| Private bytes after reads | 521.70 MiB | 6.56 MiB | 79.54× |
| Peak through chat tests | 536.78 MiB | 22.07 MiB | 24.32× |
