import assert from 'node:assert/strict';
import test from 'node:test';
import {
  extractAntigravityRefreshTokens,
  summarizeAntigravityRtInput,
} from './antigravityRtParser.ts';

test('extractAntigravityRefreshTokens extracts single, multiline, JSON, nested token, and mixed text RTs', () => {
  assert.deepEqual(
    extractAntigravityRefreshTokens('1//0gSingleToken_ABC-123'),
    ['1//0gSingleToken_ABC-123'],
  );

  assert.deepEqual(
    extractAntigravityRefreshTokens(
      '1//0gLineOne_111111\n  1//0gLineTwo_222222 \n1//0gLineOne_111111',
    ),
    ['1//0gLineOne_111111', '1//0gLineTwo_222222'],
  );

  assert.deepEqual(
    extractAntigravityRefreshTokens(
      JSON.stringify([
        { email: 'a@example.com', refresh_token: '1//0gJsonA_111111' },
        { email: 'b@example.com', refreshToken: '1//0gJsonB_222222' },
        { email: 'c@example.com', token: { refresh_token: '1//0gNestedC_333333' } },
      ]),
    ),
    ['1//0gJsonA_111111', '1//0gJsonB_222222', '1//0gNestedC_333333'],
  );

  assert.deepEqual(
    extractAntigravityRefreshTokens(
      'exported log: user=test rt="1//0gMixedText_999999", next=1//0gMixedTwo_888888.',
    ),
    ['1//0gMixedText_999999', '1//0gMixedTwo_888888'],
  );
});

test('summarizeAntigravityRtInput detects JSON, delimited lines, and raw RT counts', () => {
  const rtSummary = summarizeAntigravityRtInput('1//0gTokenAlpha123\n1//0gTokenBeta456');
  assert.equal(rtSummary.tokens.length, 2);
  assert.equal(rtSummary.hasJsonStructure, false);
  assert.equal(rtSummary.hasDelimitedLines, false);

  const jsonSummary = summarizeAntigravityRtInput('{"refresh_token":"1//0gJsonOnly123"}');
  assert.equal(jsonSummary.tokens.length, 1);
  assert.equal(jsonSummary.hasJsonStructure, true);

  const delimSummary = summarizeAntigravityRtInput(
    'a@b.com----pass----2FA----1//0gDelimited123',
  );
  assert.equal(delimSummary.hasDelimitedLines, true);
  assert.deepEqual(delimSummary.tokens, ['1//0gDelimited123']);
});

test('RT export rows do not append following fields to the credential', () => {
  assert.deepEqual(extractAntigravityRefreshTokens(
    'a@b.com----1//0gToken-123456----label\nb@c.com----1//0gOther_123456----password',
  ), ['1//0gToken-123456', '1//0gOther_123456']);
});
