;;; core:git-diff — plugin.scm. See docs/architecture.md.

(include "lib/state.scm")
(include "lib/render.scm")
(include "lib/diff.scm")
(include "lib/branch.scm")

;; ── Config ────────────────────────────────────────────────────────────────────

(define git-diff/cfg (plugin-config))
(define git-diff/signs-default (call! "stdlib/config-boolean" "core:git-diff" git-diff/cfg 'signs #t))
(define git-diff/inline-default (call! "stdlib/config-boolean" "core:git-diff" git-diff/cfg 'inline #f))
(define git-diff/ref (call! "stdlib/config-string" "core:git-diff" git-diff/cfg 'ref "HEAD"))
(define git-diff/branch-style (call! "stdlib/config-enum" "core:git-diff" git-diff/cfg 'branch-style 'parens '(parens icon)))

;; ── Lifecycle ─────────────────────────────────────────────────────────────────

;;; Every live entry point calls this first; #t when the buffer was untracked —
;;; see docs/architecture.md's "Tracking a buffer".
(define (git-diff/track! pane)
  (git-diff/ensure-entry! pane git-diff/signs-default git-diff/inline-default))

(register-hook! 'on-buffer-open
  (lambda (pane)
    (git-diff/track! pane)
    (git-diff/schedule-refresh! pane git-diff/ref)))

;;; Git can move the ref with no editor event — see docs/pipeline.md's "Hooks".
(define (git-diff/refetch-ref! pane)
  (git-diff/track! pane)
  (git-diff/invalidate-ref! pane git-diff/ref))

(register-hook! 'on-buffer-enter
  (lambda (pane)
    (git-diff/refetch-ref! pane)
    (git-diff/schedule-branch-refresh! pane git-diff/branch-style)))

(register-hook! 'on-focus-gained
  (lambda ()
    (for-each git-diff/refetch-ref! (panes))
    (let ([pane (focused-pane #:in-scope #t)])
      (when pane
        (git-diff/schedule-branch-refresh! pane git-diff/branch-style)))))

;;; Drives the branch fetch — see docs/pipeline.md's "Branch tracking (`branch.scm`)".
(register-hook! 'on-option-change
  (lambda (key value)
    (when (equal? key "statusline")
      (let ([pane (focused-pane #:in-scope #t)])
        (when pane
          (git-diff/track! pane)
          (git-diff/schedule-branch-refresh! pane git-diff/branch-style))))))

(register-hook! 'on-text-changed
  (lambda (pane changes)
    (git-diff/track! pane)
    (when (git-diff/diffable-path pane (git-diff/buffer-entry pane))
      (git-diff/schedule-refresh! pane git-diff/ref))))

(register-hook! 'on-buffer-save
  (lambda (pane)
    (git-diff/track! pane)
    (git-diff/schedule-refresh! pane git-diff/ref)
    (git-diff/schedule-branch-refresh! pane git-diff/branch-style)))

;;; A buffer that stays open after its close — see docs/pipeline.md's "Hooks".
(register-hook! 'on-buffer-close
  (lambda (pane)
    (git-diff/remove-buffer! pane)
    (when (buffer-live? pane)
      (unregister-sign-source! pane git-diff/*source*)
      (git-diff/render-diff! pane git-diff/*source* '())
      (set-statusline-text! pane "git-branch" ""))))

;; ── Commands ──────────────────────────────────────────────────────────────────

(define (git-diff/draw-for-source! pane source hunks)
  (when (equal? source git-diff/*source*)
    (error (string-append "git-diff/render-diff: the source \"" source "\" is core:git-diff's own")))
  (git-diff/track! pane)
  (git-diff/render-diff! pane source hunks)
  (git-diff/add-cover! pane source)
  (git-diff/hide-renderings! pane))

(define (git-diff/release-source! pane source)
  (git-diff/track! pane)
  (git-diff/render-diff! pane source '())
  (git-diff/remove-cover! pane source)
  (git-diff/refresh! pane git-diff/ref 'trace))

(define-command! "git-diff/render-diff"
  "Draw hunks inline in a buffer: deleted lines as virtual lines, word highlights and a line tint. Arguments: pane, a decoration source name, the `'hunks` list `diff-buffer-lines` and `buffer-revision-diff` return. The source keeps the drawing apart from every other source's; an empty list draws nothing. Until `git-diff/release-diff` releases the source, the buffer's own inline git diff is hidden; its gutter signs stay."
  git-diff/draw-for-source!)

(define-command! "git-diff/release-diff"
  "Clear what a source drew through `git-diff/render-diff` and stop hiding the buffer's own inline git diff for it. Arguments: pane, the decoration source name."
  git-diff/release-source!)

;;; `:toggle-git-signs`/`:toggle-inline-diff`'s shared completion universe — see
;;; docs/architecture.md's "Ref handling".
(register-completion-source! "git-diff:refs"
  (lambda (id input cursor)
    (let ([path (buffer-path (focused-pane))])
      (if (not path)
          (completion-emit! id '())
          (spawn-async! "git"
            '("for-each-ref" "--format=%(refname:short)" "refs/heads" "refs/tags" "refs/remotes")
            (lambda (result)
              (completion-emit! id
                (if (equal? (hashmap-ref result 'exit) 0)
                    (remove string-null? (string-split (hashmap-ref result 'stdout) "\n"))
                    '())))
            #:cwd (path-parent path)))))
  #:target 'minibuf #:match 'string)

;;; Shared body for both toggles below — see docs/architecture.md's "Ref handling".
(define (git-diff/run-toggle! pane flag set-flag! label arg)
  (let* ([untracked? (git-diff/track! pane)]
         [enabled?
          (cond
            [(string? arg)
             (git-diff/entry-set! pane set-flag! #t)
             (git-diff/entry-set! pane set-git-diff/entry-ref! arg)
             (git-diff/drop-ref-text! pane)
             #t]
            [untracked? (git-diff/entry-set! pane set-flag! #t) #t]
            [else (git-diff/toggle-flag! pane flag set-flag!)])])
    (if enabled?
        (git-diff/force-refresh! pane git-diff/ref
                                 (if (git-diff/entry-get pane git-diff/entry-ref) 'warning 'trace))
        (git-diff/hide-renderings! pane))
    (log! 'info (if enabled?
                    (string-append "git-diff: " label " on (" (git-diff/buffer-ref pane git-diff/ref) ")")
                    (string-append "git-diff: " label " off")))))

(define git-diff/toggle-signs-doc
  "Toggle gutter +/~ signs and deletion boundary marks for the current buffer's git diff.")

(define git-diff/toggle-inline-doc
  "Toggle inline git diff rendering (virtual deleted lines, word highlights, background tint).")

(define-command! "git-diff/toggle-git-signs"
  git-diff/toggle-signs-doc
  (lambda (pane) (git-diff/run-toggle! pane git-diff/entry-signs? set-git-diff/entry-signs! "signs" #f)))

(define-command! "git-diff/toggle-inline-diff"
  git-diff/toggle-inline-doc
  (lambda (pane) (git-diff/run-toggle! pane git-diff/entry-inline? set-git-diff/entry-inline! "inline diff" #f)))

(define-command! "git-diff/show-inline-diff"
  "Turn inline git diff on for a buffer, diffing against a git ref. Arguments: pane, the ref. Unlike the toggles, it never turns the rendering off; this is what `:toggle-inline-diff <ref>` does."
  (lambda (pane ref)
    (unless (string? ref)
      (error "core:git-diff: git-diff/show-inline-diff: ref must be a string"))
    (git-diff/run-toggle! pane git-diff/entry-inline? set-git-diff/entry-inline! "inline diff" ref)))

(define-command! "git-diff/inline-diff?"
  "Whether inline git diff is on for a buffer. Argument: pane. Returns #t or #f."
  (lambda (pane)
    (git-diff/track! pane)
    (git-diff/entry-get pane git-diff/entry-inline?)))

(define-typed-command! "toggle-git-signs"
  (string-append git-diff/toggle-signs-doc " Optional argument: a git ref to diff against, e.g. :toggle-git-signs HEAD~2 (default: the `ref` config value, shared with toggle-inline-diff).")
  (lambda (pane arg) (git-diff/run-toggle! pane git-diff/entry-signs? set-git-diff/entry-signs! "signs" arg))
  #:complete "git-diff:refs")

(define-typed-command! "toggle-inline-diff"
  (string-append git-diff/toggle-inline-doc " Optional argument: a git ref to diff against, e.g. :toggle-inline-diff HEAD~2 (default: the `ref` config value, shared with toggle-git-signs).")
  (lambda (pane arg) (git-diff/run-toggle! pane git-diff/entry-inline? set-git-diff/entry-inline! "inline diff" arg))
  #:complete "git-diff:refs")
