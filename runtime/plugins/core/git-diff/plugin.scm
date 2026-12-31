;;; core:git-diff — plugin.scm. See docs/architecture.md.

(include "lib/state.scm")
(include "lib/render.scm")
(include "lib/diff.scm")
(include "lib/trust.scm")
(include "lib/branch.scm")

;; ── Config ────────────────────────────────────────────────────────────────────

(define git-diff/cfg (plugin-config))
(define git-diff/signs-default (call! "stdlib/config-boolean" "core:git-diff" git-diff/cfg 'signs #t))
(define git-diff/inline-default (call! "stdlib/config-boolean" "core:git-diff" git-diff/cfg 'inline #f))
(define git-diff/ref (call! "stdlib/config-string" "core:git-diff" git-diff/cfg 'ref "HEAD"))
(define git-diff/branch-style (call! "stdlib/config-enum" "core:git-diff" git-diff/cfg 'branch-style 'parens '(parens icon)))

;; ── Lifecycle ─────────────────────────────────────────────────────────────────

;;; #t when the buffer was untracked — see docs/architecture.md's "Tracking a buffer".
(define (git-diff/track! buffer)
  (git-diff/ensure-entry! buffer git-diff/signs-default git-diff/inline-default))

(register-hook! 'on-buffer-open
  (lambda (buffer)
    (git-diff/track! buffer)
    (let ([path (git-diff/diffable-path buffer (git-diff/buffer-entry buffer))])
      (when path (git-diff/ensure-trust! buffer path)))
    (git-diff/schedule-refresh! buffer git-diff/ref)))

(register-hook! 'on-trust-changed
  (lambda ()
    (for-each (lambda (buffer) (git-diff/apply-trust! buffer git-diff/ref))
              (filter git-diff/buffer-entry (buffers)))
    (let ([pane (focused-pane #:in-scope #t)])
      (when pane
        (git-diff/schedule-branch-refresh! pane git-diff/branch-style)))))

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
(register-hook! 'on-option-changed
  (lambda (key value)
    (when (equal? key "statusline")
      (let ([pane (focused-pane #:in-scope #t)])
        (when pane
          (git-diff/track! pane)
          (git-diff/schedule-branch-refresh! pane git-diff/branch-style))))))

(register-hook! 'on-text-changed
  (lambda (buffer changes)
    (git-diff/track! buffer)
    (when (git-diff/diffable-path buffer (git-diff/buffer-entry buffer))
      (git-diff/schedule-refresh! buffer git-diff/ref))))

(register-hook! 'on-buffer-save
  (lambda (buffer)
    (git-diff/track! buffer)
    (git-diff/schedule-refresh! buffer git-diff/ref)
    (git-diff/schedule-branch-refresh! buffer git-diff/branch-style)))

;;; A buffer that stays open after its close — see docs/pipeline.md's "Hooks".
(register-hook! 'on-buffer-close
  (lambda (buffer)
    (git-diff/remove-buffer! buffer)
    (when (buffer-live? buffer)
      (unregister-sign-source! buffer git-diff/*source*)
      (git-diff/render-diff! buffer git-diff/*source* '())
      (set-statusline-text! buffer "git-branch" ""))))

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

(define-function! "git-diff/render-diff"
  "Draw diff hunks inline in a buffer."
  git-diff/draw-for-source!)

(define-function! "git-diff/release-diff"
  "Clear a source's diff and show the buffer's own."
  git-diff/release-source!)

;;; Ref completion for the toggle commands — see docs/architecture.md's "Ref handling".
(register-completion-source! "git-diff:refs"
  (lambda (id input cursor)
    (let ([path (buffer-path (focused-pane))])
      (if (not (and path (git-diff/git-runs? path)))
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
            [else (git-diff/toggle-flag! pane flag set-flag!)])]
         [path (buffer-path pane)])
    (if enabled?
        (git-diff/force-refresh! pane git-diff/ref
                                 (if (git-diff/entry-get pane git-diff/entry-ref) 'warning 'trace))
        (git-diff/hide-renderings! pane))
    (cond
      [(not enabled?) (log! 'info (string-append "git-diff: " label " off"))]
      [(and path (not (git-diff/git-allowed? path)))
       (log! 'warning (string-append "git-diff: " label " on, but git does not run in a folder you have not trusted: use :trust"))]
      [else
       (log! 'info (string-append "git-diff: " label " on (" (git-diff/buffer-ref pane git-diff/ref) ")"))])))

(define git-diff/toggle-signs-doc
  "Toggle the buffer's git diff gutter signs.")

(define git-diff/toggle-inline-doc
  "Toggle the buffer's inline git diff.")

(define-command! "git-diff/toggle-git-signs"
  git-diff/toggle-signs-doc
  (lambda (pane) (git-diff/run-toggle! pane git-diff/entry-signs? set-git-diff/entry-signs! "signs" #f)))

(define-command! "git-diff/toggle-inline-diff"
  git-diff/toggle-inline-doc
  (lambda (pane) (git-diff/run-toggle! pane git-diff/entry-inline? set-git-diff/entry-inline! "inline diff" #f)))

(define-function! "git-diff/show-inline-diff"
  "Turn a buffer's inline git diff on against a ref."
  (lambda (pane ref)
    (unless (string? ref)
      (error "core:git-diff: git-diff/show-inline-diff: ref must be a string"))
    (git-diff/run-toggle! pane git-diff/entry-inline? set-git-diff/entry-inline! "inline diff" ref)))

(define-function! "git-diff/inline-diff?"
  "Tell whether a buffer's inline git diff is on."
  (lambda (pane)
    (git-diff/track! pane)
    (git-diff/entry-get pane git-diff/entry-inline?)))

(define-typed-command! "toggle-git-signs"
  (string-append git-diff/toggle-signs-doc " The ref defaults to the `ref` config value.")
  (lambda (pane arg) (git-diff/run-toggle! pane git-diff/entry-signs? set-git-diff/entry-signs! "signs" arg))
  #:complete "git-diff:refs" #:usage "[<ref>]")

(define-typed-command! "toggle-inline-diff"
  (string-append git-diff/toggle-inline-doc " The ref defaults to the `ref` config value.")
  (lambda (pane arg) (git-diff/run-toggle! pane git-diff/entry-inline? set-git-diff/entry-inline! "inline diff" arg))
  #:complete "git-diff:refs" #:usage "[<ref>]")
