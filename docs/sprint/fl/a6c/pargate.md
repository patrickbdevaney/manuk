| arm | runs ctrl/+par | passes ctrl/+par | infra ctrl/+par | calls/turn ctrl | calls/turn +par | turns/task ctrl/+par | median s/task unthrottled ctrl/+par |
|---|---|---|---|---|---|---|---|
| chrome-mcp | 9/9 | 9/9 | 0/0 | 0.79 | 0.79 | 4.7/4.7 | 12.17/12.69 |
| engine-proc-full | 9/9 | 9/9 | 0/0 | 0.79 | 0.79 | 4.7/4.7 | 2.80/2.46 |
| pw-proc | 9/9 | 9/9 | 0/0 | 0.84 | 0.84 | 6.3/6.3 | 8.91/8.87 |

ratio chrome-mcp / engine-proc-full, control: 4.35x [4.29-4.35 per rep]

ratio chrome-mcp / engine-proc-full, parallel: 5.16x [4.19-6.39 per rep]

GATE RED: chrome-mcp calls/turn 0.79 < 1.5; engine-proc-full calls/turn 0.79 < 1.5; pw-proc calls/turn 0.84 < 1.5
