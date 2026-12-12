// Both the local runner and the sample verifier use the same Cel execution limits.
export const playgroundOptions = [
  '--no-io', '--json', '--timeout-ms', '2800', '--memory-bytes', '16777216',
  '--output-bytes', '8192', '--max-depth', '128', '--max-actors', '32',
  '--workers', '2', '--mailbox-capacity', '64'
];
