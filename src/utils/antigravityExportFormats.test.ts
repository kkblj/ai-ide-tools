import assert from 'node:assert/strict';
import test from 'node:test';
import {
  buildAntigravityExportContent,
  maskAntigravityRtLine,
  maskAntigravityRtPreviewContent,
} from './antigravityExportFormats.ts';
import { extractAntigravityRefreshTokens } from './antigravityRtParser.ts';

const SAMPLE_RAW_JSON = JSON.stringify(
  [
    {
      email: 'alice@example.com',
      refresh_token: '1//0gAliceRefreshTokenExample_AA11',
      tags: ['work'],
      notes: 'primary',
      aux_email: 'alice-backup@example.com',
      two_factor_secret: 'JBSWY3DPEHPK3PXP',
      account_password: 'secret-password',
      phone_number: '13800000000',
      mail_url: 'https://mail.example.test/alice',
    },
    {
      email: 'bob@example.com',
      refresh_token: '  1//0gBobRefreshTokenExample_BB22  ',
    },
  ],
  null,
  2,
);

test('buildAntigravityExportContent strips sensitive notes in JSON mode unless explicitly included', () => {
  const excluded = buildAntigravityExportContent(SAMPLE_RAW_JSON, 'json', {
    includeSensitiveNotes: false,
  });
  assert.equal(excluded.format, 'json');
  assert.equal(excluded.extension, 'json');
  assert.equal(excluded.filterName, 'JSON');
  assert.equal(excluded.fileNameSuffix, '');
  assert.equal(excluded.totalAccountCount, 2);
  assert.equal(excluded.exportedCount, 2);

  const parsedExcluded = JSON.parse(excluded.content) as Array<Record<string, unknown>>;
  assert.equal(parsedExcluded[0].email, 'alice@example.com');
  assert.equal(parsedExcluded[0].refresh_token, '1//0gAliceRefreshTokenExample_AA11');
  assert.equal(parsedExcluded[0].notes, 'primary');
  assert.equal(parsedExcluded[0].aux_email, 'alice-backup@example.com');
  assert.equal('two_factor_secret' in parsedExcluded[0], false);
  assert.equal('account_password' in parsedExcluded[0], false);
  assert.equal('phone_number' in parsedExcluded[0], false);
  assert.equal('mail_url' in parsedExcluded[0], false);

  const included = buildAntigravityExportContent(SAMPLE_RAW_JSON, 'json', {
    includeSensitiveNotes: true,
  });
  assert.equal(included.content, SAMPLE_RAW_JSON);
});

test('buildAntigravityExportContent builds one-per-line RT text compatible with RT importer', () => {
  const result = buildAntigravityExportContent(SAMPLE_RAW_JSON, 'rt');
  assert.equal(result.format, 'rt');
  assert.equal(result.extension, 'txt');
  assert.equal(result.filterName, 'Text');
  assert.equal(result.fileNameSuffix, '_rt');
  assert.equal(result.totalAccountCount, 2);
  assert.equal(result.exportedCount, 2);
  assert.equal(result.skippedNoRtCount, 0);
  assert.equal(result.duplicateRtCount, 0);
  assert.equal(
    result.content,
    '1//0gAliceRefreshTokenExample_AA11\n1//0gBobRefreshTokenExample_BB22',
  );

  // Round-trip check with the RT import parser
  assert.deepEqual(extractAntigravityRefreshTokens(result.content), [
    '1//0gAliceRefreshTokenExample_AA11',
    '1//0gBobRefreshTokenExample_BB22',
  ]);
});

test('buildAntigravityExportContent skips pending_oauth and empty RT entries and deduplicates tokens', () => {
  const mixedRaw = JSON.stringify([
    { email: 'ok1@example.com', refresh_token: '1//0gFirstToken_1111' },
    { email: 'pending@example.com', pending_oauth: true },
    { email: 'pending-with-stale@example.com', pending_oauth: true, refresh_token: '1//0gStalePending_0000' },
    { email: 'empty@example.com', refresh_token: '   ' },
    { email: 'dup@example.com', refresh_token: '1//0gFirstToken_1111' },
    { email: 'camel@example.com', refreshToken: '1//0gCamelToken_2222' },
    { email: 'nested@example.com', token: { refresh_token: '1//0gNestedToken_3333' } },
  ]);

  const result = buildAntigravityExportContent(mixedRaw, 'rt');
  assert.equal(result.totalAccountCount, 7);
  assert.equal(result.exportedCount, 3);
  assert.equal(result.skippedNoRtCount, 3);
  assert.equal(result.duplicateRtCount, 1);
  assert.equal(
    result.content,
    '1//0gFirstToken_1111\n1//0gCamelToken_2222\n1//0gNestedToken_3333',
  );
});

test('buildAntigravityExportContent returns empty content when no accounts have refresh tokens', () => {
  const pendingOnly = JSON.stringify([
    { email: 'pending1@example.com', pending_oauth: true },
    { email: 'pending2@example.com', pending_oauth: true },
  ]);

  const result = buildAntigravityExportContent(pendingOnly, 'rt');
  assert.equal(result.content, '');
  assert.equal(result.totalAccountCount, 2);
  assert.equal(result.exportedCount, 0);
  assert.equal(result.skippedNoRtCount, 2);
});

test('maskAntigravityRtPreviewContent masks each RT line without exposing middle characters or length', () => {
  assert.equal(maskAntigravityRtLine('1//0gVeryLongRefreshTokenExampleBk'), '1//***Bk');
  assert.equal(maskAntigravityRtLine('ab'), '**');
  assert.equal(maskAntigravityRtLine('abc'), 'a*c');
  assert.equal(maskAntigravityRtLine('abcd'), 'a**d');
  assert.equal(maskAntigravityRtLine('abcdef'), 'ab***ef');

  const masked = maskAntigravityRtPreviewContent(
    '1//0gShortToken_A1\n1//0gMuchMuchLongerRefreshTokenValue_Z9',
  );
  assert.equal(masked, '1//***A1\n1//***Z9');
  assert.equal(maskAntigravityRtPreviewContent(''), '');
});
