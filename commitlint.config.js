module.exports = {
  rules: {
    'type-enum': [2, 'always', ['feat', 'fix', 'test', 'docs', 'refactor', 'chore', 'style', 'perf', 'build', 'ci']],
    'type-case': [2, 'always', 'lower-case'],
    'type-empty': [2, 'never'],
    'subject-empty': [2, 'never'],
    'subject-full-stop': [0],  // 允许中文句号结尾
    'header-max-length': [2, 'always', 200],  // 中文 subject 可能较长
    'body-leading-blank': [1, 'always'],
  },
};
