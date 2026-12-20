import js from '@eslint/js'
import globals from 'globals'
import reactHooks from 'eslint-plugin-react-hooks'
import jsxA11y from 'eslint-plugin-jsx-a11y'
import reactRefresh from 'eslint-plugin-react-refresh'
import tseslint from 'typescript-eslint'
import { defineConfig, globalIgnores } from 'eslint/config'

export default defineConfig([
  globalIgnores(['dist']),
  {
    files: ['**/*.{ts,tsx}'],
    extends: [
      js.configs.recommended,
      tseslint.configs.recommended,
      reactHooks.configs.flat.recommended,
      reactRefresh.configs.vite,
      jsxA11y.flatConfigs.recommended,
    ],
    languageOptions: {
      globals: globals.browser,
    },
    rules: {
      '@typescript-eslint/no-unused-vars': ['error', { argsIgnorePattern: '^_' }],
      // `stableMemo` (src/lib/stableMemo.tsx) wraps a component like `memo` does (#844).
      'react-refresh/only-export-components': ['error', { allowConstantExport: true, extraHOCs: ['stableMemo'] }],
      // Accessibility lint (#1458), jsx-a11y's recommended rules with these exceptions; axe
      // (src/test/axe.ts) checks the rendered result. Keys bubble from focusable children to
      // the element that handles them (Escape closes a form, a pane's shortcuts), so a key
      // handler on a non-interactive element is delegation, not a control: only mouse handlers
      // count there.
      'jsx-a11y/no-static-element-interactions': [
        'error',
        { allowExpressionValues: true, handlers: ['onClick', 'onMouseDown', 'onMouseUp', 'onKeyPress'] },
      ],
      'jsx-a11y/no-noninteractive-element-interactions': [
        'error',
        {
          handlers: ['onClick', 'onError', 'onLoad', 'onMouseDown', 'onMouseUp', 'onKeyPress'],
          body: ['onError', 'onLoad'],
          iframe: ['onError', 'onLoad'],
          img: ['onError', 'onLoad'],
        },
      ],
      // Long output (`pre`) and scrollable regions take the focus so the keyboard can scroll
      // them (axe's scrollable-region-focusable); a focusable separator is a widget in ARIA
      // (the split views' dividers, moved with the arrow keys).
      'jsx-a11y/no-noninteractive-tabindex': [
        'error',
        { tags: ['pre'], roles: ['tabpanel', 'region', 'separator'], allowExpressionValues: true },
      ],
      // aria-query, which this rule reads, still requires aria-selected on a treeitem (ARIA
      // 1.1); ARIA 1.2 doesn't, and the trees mark the selected row with it only where one is
      // selected. axe's aria-required-attr checks the rendered roles with current data.
      'jsx-a11y/role-has-required-aria-props': 'off',
      // A treeitem or option takes clicks, but its keys go to the widget that owns it: the tree's
      // roving tab stop, or the field whose aria-activedescendant points at the option. A static
      // or non-interactive element with a click handler is still caught by the rules above.
      'jsx-a11y/click-events-have-key-events': 'off',
      // The reset modes' labels hold their text three levels down (label > span > strong).
      'jsx-a11y/label-has-associated-control': ['error', { depth: 3 }],
    },
  },
  {
    // Transport-isolation rule: UI code depends only on `RepoClient`, never on a
    // concrete transport. Only files under `src/ipc/` (the transport implementations
    // themselves) may import `@tauri-apps/*` or `vscode` directly — scoped to all of `src/`
    // so any future directory (not just today's `src/components`/`src/state`) is covered
    // by construction.
    files: ['src/**/*.{ts,tsx}'],
    ignores: ['src/ipc/**/*.{ts,tsx}'],
    rules: {
      'no-restricted-imports': [
        'error',
        {
          patterns: [
            {
              group: ['@tauri-apps/*'],
              message: 'UI code must go through frontend/src/ipc/RepoClient.',
            },
            {
              group: ['vscode'],
              message: 'UI code must go through frontend/src/ipc/RepoClient.',
            },
          ],
        },
      ],
    },
  },
])
