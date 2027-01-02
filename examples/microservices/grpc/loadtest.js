import { check, fail } from 'k6';
import { scenario } from 'k6/execution';
import http from 'k6/http';

const host = __ENV.TARGET_HOST || '127.0.0.1';
const rate = Number(__ENV.RPC_RATE || 50);
const lookup = `http://${host}:8083/lookup`;
const ok = http.expectedStatuses(200);
const missing = http.expectedStatuses(404);

export const options = {
  scenarios: {
    lookups: {
      executor: 'constant-arrival-rate',
      rate,
      timeUnit: '1s',
      duration: __ENV.RPC_DURATION || '2m',
      preAllocatedVUs: Math.min(200, rate * 2),
      maxVUs: Math.max(200, rate * 2),
    },
  },
  thresholds: {
    http_req_failed: ['rate==0'],
    checks: ['rate==1'],
    dropped_iterations: ['count==0'],
    'http_req_duration{operation:lookup}': ['p(95)<500'],
  },
};

export function setup() {
  const name = 'RPC demo';
  const response = http.post(
    `http://${host}:${__ENV.USERS_HTTP_PORT || 8081}/users`,
    JSON.stringify({ name, email: 'rpc@example.com' }),
    { headers: { 'Content-Type': 'application/json' }, responseCallback: ok },
  );
  if (response.status !== 200) fail(`Could not create user: HTTP ${response.status}`);
  return { id: response.json('id'), name };
}

export default function ({ id, name }) {
  // The Users service assigns IDs starting at 1.
  const miss = scenario.iterationInTest % 10 === 9;
  const response = http.get(`${lookup}/${miss ? 0 : id}`, {
    responseCallback: miss ? missing : ok,
    tags: { operation: 'lookup', name: 'GET /lookup/{id}' },
  });
  if (miss) {
    check(response, { 'missing user returns empty 404': (r) => r.status === 404 && r.body === '' });
  } else {
    check(response, { 'lookup returns user name': (r) => r.status === 200 && r.json() === name });
  }
}
