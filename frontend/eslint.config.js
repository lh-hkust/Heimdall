/**
 * ESLint 扁平配置（R4 交付防线：前端静态门禁）。
 *
 * 背景：项目此前没有任何前端静态检查——`FolderPickerModal.vue` 里
 * `onMounted` 导入未使用（懒挂载回归的直接征兆）在构建阶段完全不可见，
 * 直到用户反馈"只弹框不加载目录"才被发现。
 *
 * 规则取舍：只启用**能防缺陷**的规则，不引入风格噪音（避免 Agent 在海量
 * 风格告警中失去信号）：
 * - no-unused-vars：捕获"导入未使用/声明未使用"（本次事故的直接类型）
 * - no-undef：捕获未声明标识符（幽灵变量）
 * - vue/no-unused-components / no-unused-vars（vue 模板）：未使用组件/变量
 * - no-dupe-keys / no-unreachable / valid-typeof 等正确性规则
 *
 * 运行：`npm run lint`（CI 与 Agent preflight 共用）。
 */
import js from '@eslint/js'
import pluginVue from 'eslint-plugin-vue'
import globals from 'globals'

export default [
  {
    ignores: [
      'dist/**',
      'node_modules/**',
      'src/editor/bundles/**',
      'tests/**', // 测试脚本用 Node 环境与动态断言，单独治理
      'public/**',
    ],
  },
  js.configs.recommended,
  ...pluginVue.configs['flat/recommended'],
  {
    languageOptions: {
      ecmaVersion: 2023,
      sourceType: 'module',
      globals: {
        ...globals.browser,
        __pinia: 'readonly',
      },
    },
    rules: {
      // 防缺陷核心（error）
      'no-unused-vars': [
        'error',
        {
          args: 'after-used',
          argsIgnorePattern: '^_',
          varsIgnorePattern: '^_',
          caughtErrors: 'none',
        },
      ],
      'no-undef': 'error',
      'no-dupe-keys': 'error',
      'no-dupe-args': 'error',
      'no-unreachable': 'error',
      'no-constant-condition': ['error', { checkLoops: false }],
      'no-empty': ['error', { allowEmptyCatch: true }],
      'vue/no-unused-components': 'error',
      'vue/no-unused-vars': 'error',
      'vue/no-dupe-keys': 'error',
      // 风格类：关闭（不作为门禁，避免噪音掩盖缺陷）
      'vue/multi-word-component-names': 'off',
      'vue/require-default-prop': 'off',
      'vue/attributes-order': 'off',
      'vue/max-attributes-per-line': 'off',
      'vue/html-self-closing': 'off',
      'vue/singleline-html-element-content-newline': 'off',
      'vue/html-indent': 'off',
      'vue/html-closing-bracket-newline': 'off',
      'no-console': 'off',
    },
  },
]