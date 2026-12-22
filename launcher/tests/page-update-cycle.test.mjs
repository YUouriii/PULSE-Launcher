import assert from 'node:assert/strict'
import test from 'node:test'
import ts from 'typescript'
import { statements } from './launcher-source.mjs'

// A page update runs from updateChrome. It must never call back into the
// chrome/render entry points, or the launcher recurses until the stack dies
// (RangeError: Maximum call stack size exceeded).
const forbidden = new Set(['updateChrome', 'updateQuickGraphics', 'renderPane', 'drawSettingsTabContent', 'mountShell'])

test('page update hooks never re-enter shell rendering', () => {
  const declarations = statements.filter(node => ts.isVariableStatement(node))
  const pageObjects = []
  for (const node of declarations) {
    for (const declaration of node.declarationList.declarations) {
      if (!declaration.initializer || !ts.isObjectLiteralExpression(declaration.initializer)) continue
      const update = declaration.initializer.properties.find(prop =>
        ts.isMethodDeclaration(prop) && prop.name?.getText() === 'update')
      if (update) pageObjects.push([declaration.name.getText(), update])
    }
  }
  assert.ok(pageObjects.length > 0, 'expected at least one page with an update hook')
  for (const [name, update] of pageObjects) {
    const calls = []
    function scan(node) {
      if (ts.isCallExpression(node)) {
        const callee = node.expression.getText()
        const last = callee.split('.').at(-1)
        if (forbidden.has(callee) || forbidden.has(last)) calls.push(callee)
      }
      ts.forEachChild(node, scan)
    }
    scan(update)
    assert.deepEqual(calls, [], name + '.update re-enters rendering')
  }
})
