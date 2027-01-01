;;; core:markdown — plugin.scm. See docs/architecture.md.

(include "lib/state.scm")
(include "lib/queries.scm")
(include "lib/blocks.scm")
(include "lib/entities.scm")
(include "lib/inline.scm")
(include "lib/table.scm")
(include "lib/render.scm")
(include "lib/text.scm")
(include "lib/destinations.scm")
(include "lib/links.scm")
(include "lib/paths.scm")
(include "lib/lists.scm")
(include "lib/list-commands.scm")
(include "lib/headings.scm")
(include "lib/cells.scm")
(include "lib/moves.scm")
(include "lib/table-commands.scm")
(include "lib/styles.scm")

;; ── Config ────────────────────────────────────────────────────────────────────

(define md-preview/cfg (plugin-config))
(define md-preview/enabled-default
  (call! "stdlib/config-boolean" "core:markdown" md-preview/cfg 'preview #t))
(define md-preview/rule-width
  (call! "stdlib/config-integer" "core:markdown" md-preview/cfg 'rule-width 40 1))
(define md-lists/enabled
  (call! "stdlib/config-boolean" "core:markdown" md-preview/cfg 'continue-lists #t))

;; ── Rendering ─────────────────────────────────────────────────────────────────

(define (md-preview/track! buffer)
  (md-preview/track-buffer! buffer md-preview/enabled-default))

(define (md-preview/render! pane)
  (md-preview/render-buffer! pane md-preview/rule-width))

(define md-preview/render-soon!
  (debounce-by 50 md-preview/render!))

(define (md-preview/warn-missing-grammars!)
  (for-each
    (lambda (name)
      (unless (language-has-grammar? name)
        (md-preview/warn-once! name
          (string-append "markdown: no " name " grammar, so its syntax shows raw;"
                         " run :plum-install-grammar " name))))
    '("markdown" "markdown.inline")))

;; ── Lifecycle ─────────────────────────────────────────────────────────────────

(define md-preview/keymap "markdown")

(register-hook! 'on-buffer-open
  (lambda (buffer)
    (md-preview/warn-missing-grammars!)
    (attach-keymap! buffer md-preview/keymap)))

(register-hook! 'on-viewport-changed
  (lambda (pane range headers) (md-preview/render! pane)))

(register-hook! 'on-syntax-changed
  (lambda (buffer)
    (md-preview/track! buffer)
    (md-preview/note-tree! buffer)
    (md-links/follow-waiting! buffer)
    (md-preview/render-soon! buffer)))

(register-hook! 'on-buffer-close
  (lambda (buffer)
    (md-preview/remove-buffer! buffer)
    (when (buffer-live? buffer)
      (md-preview/clear! buffer)
      (detach-keymap! buffer md-preview/keymap))))

;; ── Links ─────────────────────────────────────────────────────────────────────

(register-hook! 'on-paste
  (lambda (pane pasted previous) (md-links/paste-link pane pasted previous)))

(define-command! "markdown/follow-link"
  "Follow the link under the cursor."
  md-links/follow-or-read!)

;;; See docs/links.md's "Without core:paths".
(if (name-exists? "paths/set-link-syntax!")
    (call! "paths/set-link-syntax!" "markdown" (list #\( #\<) md-paths/site-at md-links/follow!)
    (bind-key! 'normal "g o" "markdown/follow-link" #:keymap md-preview/keymap))

;; ── Lists ─────────────────────────────────────────────────────────────────────

(define-command! "markdown/enter"
  "Break the line, continuing a list or quote."
  md-lists/enter!)

(define-command! "markdown/open-below"
  "Open a line below, continuing a list or quote."
  (lambda (pane) (md-lists/open! pane #t))
  #:repeatable #t)

(define-command! "markdown/open-above"
  "Open a line above, continuing a list or quote."
  (lambda (pane) (md-lists/open! pane #f))
  #:repeatable #t)

(define-command! "markdown/toggle-task"
  "Check or uncheck the selected task boxes."
  md-lists/toggle-tasks!
  #:repeatable #t)

(bind-key! 'normal "G X" "markdown/toggle-task" #:keymap md-preview/keymap)

;; ── Headings ─────────────────────────────────────────────────────────────────

(define-command! "markdown/heading"
  "Toggle headings on the selected lines."
  md-headings/set!
  #:repeatable #t)

(bind-key! 'normal "G H" "markdown/heading" #:keymap md-preview/keymap)

;; ── Inline styles ─────────────────────────────────────────────────────────────

(define-command! "markdown/bold"
  "Toggle bold on the selections."
  (md-styles/toggler "bold" "**")
  #:repeatable #t)

(define-command! "markdown/italic"
  "Toggle italic on the selections."
  (md-styles/toggler "italic" "*")
  #:repeatable #t)

(define-command! "markdown/code"
  "Toggle inline code on the selections."
  (md-styles/toggler "code" "`")
  #:repeatable #t)

(define-command! "markdown/strikethrough"
  "Toggle strikethrough on the selections."
  (md-styles/toggler "strikethrough" "~~")
  #:repeatable #t)

(bind-key! 'normal "M B" "markdown/bold" #:keymap md-preview/keymap)
(bind-key! 'normal "M I" "markdown/italic" #:keymap md-preview/keymap)
(bind-key! 'normal "M C" "markdown/code" #:keymap md-preview/keymap)
(bind-key! 'normal "M S" "markdown/strikethrough" #:keymap md-preview/keymap)

;; ── Tables ────────────────────────────────────────────────────────────────────

(define-command! "markdown/select-cell"
  "Select the text of each selection's table cell."
  (lambda (pane) (md-tables/select-cells! pane #f)))

(define-command! "markdown/select-around-cell"
  "Select each selection's table cell with its pipe."
  (lambda (pane) (md-tables/select-cells! pane #t)))

(define-command! "markdown/select-column"
  "Select the table column of the primary selection."
  md-tables/select-column!)

(bind-key! 'normal "m i |" "markdown/select-cell" #:keymap md-preview/keymap)
(bind-key! 'normal "m a |" "markdown/select-around-cell" #:keymap md-preview/keymap)
(bind-key! 'normal "m |" "markdown/select-column" #:keymap md-preview/keymap)

(define-command! "markdown/move-row-up"
  "Move the selected table rows up."
  (lambda (pane) (md-tables/move-rows! pane #f))
  #:repeatable #t)

(define-command! "markdown/move-row-down"
  "Move the selected table rows down."
  (lambda (pane) (md-tables/move-rows! pane #t))
  #:repeatable #t)

(define-command! "markdown/move-column-left"
  "Move the selected table columns left."
  (lambda (pane) (md-tables/move-columns! pane #f))
  #:repeatable #t)

(define-command! "markdown/move-column-right"
  "Move the selected table columns right."
  (lambda (pane) (md-tables/move-columns! pane #t))
  #:repeatable #t)

(bind-key! 'normal "G T k" "markdown/move-row-up" #:keymap md-preview/keymap)
(bind-key! 'normal "G T up" "markdown/move-row-up" #:keymap md-preview/keymap)
(bind-key! 'normal "G T j" "markdown/move-row-down" #:keymap md-preview/keymap)
(bind-key! 'normal "G T down" "markdown/move-row-down" #:keymap md-preview/keymap)
(bind-key! 'normal "G T h" "markdown/move-column-left" #:keymap md-preview/keymap)
(bind-key! 'normal "G T left" "markdown/move-column-left" #:keymap md-preview/keymap)
(bind-key! 'normal "G T l" "markdown/move-column-right" #:keymap md-preview/keymap)
(bind-key! 'normal "G T right" "markdown/move-column-right" #:keymap md-preview/keymap)

(when md-lists/enabled
  (register-hook! 'on-text-changed
    (lambda (buffer changes) (md-lists/renumber-edited! buffer changes)))
  (bind-key! 'insert "enter" "markdown/enter" #:keymap md-preview/keymap)
  (bind-key! 'normal "o" "markdown/open-below" #:keymap md-preview/keymap)
  (bind-key! 'normal "O" "markdown/open-above" #:keymap md-preview/keymap))

;; ── Commands ──────────────────────────────────────────────────────────────────

(define (md-preview/toggle! pane)
  (unless (md-preview/markdown-buffer? pane)
    (error "markdown: the current buffer is not a Markdown buffer"))
  (md-preview/track! pane)
  (let ([on? (md-preview/toggle-enabled! pane)])
    (if on?
        (md-preview/render! pane)
        (md-preview/clear! pane))
    (log! 'info (if on? "markdown preview on" "markdown preview off"))))

(define md-preview/toggle-doc
  "Toggle the buffer's Markdown preview.")

(define-command! "markdown/toggle-preview" md-preview/toggle-doc md-preview/toggle!)

(define-typed-command! "toggle-markdown-preview" md-preview/toggle-doc md-preview/toggle!)

(register-text-formatter! "markdown"
  (lambda (text parsed)
    (md-preview/format-text text parsed md-preview/rule-width)))
