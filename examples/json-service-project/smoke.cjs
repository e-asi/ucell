// Reuse the same real TCP scenarios for the linked, multi-file Actor service.
process.argv[3]=__dirname;
require('../json-service/smoke.cjs');
