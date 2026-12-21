import assert from 'node:assert/strict';
import test from 'node:test';
import {
  KIRO_AWS_REGIONS,
  maskKiroSecret,
  parseKiroOidcBatchInput,
  parseKiroSsoTokenBatchInput,
  splitKiroCredentialLine,
} from './kiroOidcParser';

const defaultOpts = {
  loginType: 'builderId' as const,
  socialProvider: 'Google' as const,
  region: 'us-east-1',
};

test('includes all standard AWS regions with us-east-1 first', () => {
  assert.ok(KIRO_AWS_REGIONS.length >= 20);
  assert.equal(KIRO_AWS_REGIONS[0].value, 'us-east-1');
});

test('splits ---- lines while preserving extra hyphens inside token values', () => {
  const parts = splitKiroCredentialLine(
    'user@example.com----pass----rt-end-----cid-123----secret-456----BuilderId',
  );
  assert.deepEqual(parts, [
    'user@example.com',
    'pass',
    'rt-end-',
    'cid-123',
    'secret-456',
    'BuilderId',
  ]);
});

test('parses JSON array and nested kiro-account-manager exports', () => {
  const raw = JSON.stringify([
    {
      email: 'builder@example.com',
      credentials: {
        refreshToken: 'rt_builder',
        clientId: 'cid_1',
        clientSecret: 'csec_1',
        region: 'us-west-2',
        provider: 'BuilderId',
      },
    },
    {
      email: 'gh@example.com',
      refresh_token: 'rt_social',
      authMethod: 'social',
      provider: 'Github',
    },
  ]);

  const entries = parseKiroOidcBatchInput(raw, defaultOpts);
  assert.equal(entries.length, 2);
  assert.deepEqual(entries[0].input, {
    refreshToken: 'rt_builder',
    clientId: 'cid_1',
    clientSecret: 'csec_1',
    region: 'us-west-2',
    loginType: 'builderId',
    socialProvider: undefined,
    startUrl: undefined,
    clientIdHash: undefined,
    label: 'builder@example.com',
  });
  assert.deepEqual(entries[1].input, {
    refreshToken: 'rt_social',
    clientId: undefined,
    clientSecret: undefined,
    region: 'us-east-1',
    loginType: 'social',
    socialProvider: 'Github',
    startUrl: undefined,
    clientIdHash: undefined,
    label: 'gh@example.com',
  });
});

test('parses 5/6-column kami format, 3/4-column format, and social bare lines', () => {
  const raw = [
    '# comment line',
    'alice@example.com----no_password----rt_a----cid_a----sec_a----Enterprise----eu-central-1',
    'rt_b|cid_b|sec_b|ap-northeast-1',
    'bob@example.com----rt_social_only',
    'rt_bare_social',
  ].join('\n');

  const entries = parseKiroOidcBatchInput(raw, {
    loginType: 'builderId',
    socialProvider: 'Github',
    region: 'us-east-1',
  });

  assert.equal(entries.length, 4);
  assert.equal(entries[0].input.label, 'alice@example.com');
  assert.equal(entries[0].input.refreshToken, 'rt_a');
  assert.equal(entries[0].input.clientId, 'cid_a');
  assert.equal(entries[0].input.clientSecret, 'sec_a');
  assert.equal(entries[0].input.loginType, 'enterprise');
  assert.equal(entries[0].input.region, 'eu-central-1');

  assert.equal(entries[1].input.refreshToken, 'rt_b');
  assert.equal(entries[1].input.clientId, 'cid_b');
  assert.equal(entries[1].input.clientSecret, 'sec_b');
  assert.equal(entries[1].input.loginType, 'builderId');
  assert.equal(entries[1].input.region, 'ap-northeast-1');

  assert.equal(entries[2].input.label, 'bob@example.com');
  assert.equal(entries[2].input.refreshToken, 'rt_social_only');
  assert.equal(entries[2].input.loginType, 'social');
  assert.equal(entries[2].input.socialProvider, 'Github');

  assert.equal(entries[3].input.refreshToken, 'rt_bare_social');
  assert.equal(entries[3].input.loginType, 'social');
  assert.equal(entries[3].input.socialProvider, 'Github');
});

test('cleans and deduplicates multi-line SSO tokens', () => {
  const raw = [
    '# pasted from cookies',
    'x-amz-sso_authn=eyJlbmMiOiJBMjU2; Path=/; HttpOnly',
    '  eyJlbmMiOiJBMjU2  ',
    '"eyJ0b2tlbl8y"',
    '',
  ].join('\n');

  assert.deepEqual(parseKiroSsoTokenBatchInput(raw), [
    'eyJlbmMiOiJBMjU2',
    'eyJ0b2tlbl8y',
  ]);
});

test('masks secrets safely', () => {
  assert.equal(maskKiroSecret(''), '-');
  assert.equal(maskKiroSecret('short123'), 'sho***23');
  assert.equal(
    maskKiroSecret('eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9'),
    'eyJhbGci...pXVCJ9',
  );
});

test('SSO tokens can be extracted from a complete Cookie header in any position', () => {
  assert.deepEqual(parseKiroSsoTokenBatchInput([
    'Cookie: session=other; x-amz-sso_authn=token==; theme=dark',
    'Cookie=x-amz-sso_authn=token==; Path=/',
    'x-amz-sso_authn="second"; Path=/',
  ].join('\n')), ['token==', 'second']);
});

test('explicit JSON login types override batch defaults, including incomplete OIDC credentials', () => {
  for (const loginType of ['enterprise', 'builderId'] as const) {
    const [entry] = parseKiroOidcBatchInput(JSON.stringify({ refreshToken: 'rt', loginType }), {
      ...defaultOpts, loginType: 'social',
    });
    assert.equal(entry.input.loginType, loginType);
  }
  const [enterprise] = parseKiroOidcBatchInput(JSON.stringify({
    refreshToken: 'rt', authMethod: 'idc', provider: 'Enterprise', clientId: 'cid', clientSecret: 'secret',
  }), defaultOpts);
  assert.equal(enterprise.input.loginType, 'enterprise');
});

test('malformed or unrelated JSON is never submitted as a Social refresh token', () => {
  for (const raw of ['{"refreshToken":', '{}', '[]', '{"accounts": []}']) {
    assert.deepEqual(parseKiroOidcBatchInput(raw, defaultOpts), []);
  }
});
