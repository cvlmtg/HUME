;;; core:git-diff — diff.scm. See docs/pipeline.md.

;;; Calls `paint!` with `target` when it differs from what `painted` reads in `entry`,
;;; and records `target` with `set-painted!`.
(define (git-diff/reconcile-rendering! entry pane painted set-painted! target paint!)
  (unless (equal? (painted entry) target)
    (paint! pane target)
    (set-painted! entry target)))

(define (git-diff/signs-visible? entry)
  (git-diff/entry-signs? entry))

(define (git-diff/inline-visible? entry)
  (and (git-diff/entry-inline? entry) (null? (git-diff/entry-covered-by entry))))

;;; The file `pane`'s buffer diffs, or #f when it has none or `entry` shows no rendering.
(define (git-diff/diffable-path pane entry)
  (and entry
       (or (git-diff/signs-visible? entry) (git-diff/inline-visible? entry))
       (buffer-path pane)))

(define (git-diff/reconcile-signs! entry pane signs)
  (git-diff/reconcile-rendering! entry pane git-diff/entry-signs-painted
                                 set-git-diff/entry-signs-painted! signs git-diff/render-signs!))

(define (git-diff/reconcile-inline! entry pane target)
  (git-diff/reconcile-rendering! entry pane git-diff/entry-inline-painted
                                 set-git-diff/entry-inline-painted! target
    (lambda (p hunks) (git-diff/render-diff! p git-diff/*source* hunks))))

;;; Paints `hunks` in each visible rendering of `pane`'s entry and clears each hidden one.
(define (git-diff/apply-hunks! pane hunks)
  (let ([entry (git-diff/buffer-entry pane)])
    (git-diff/reconcile-signs! entry pane
      (if (git-diff/signs-visible? entry) (append-map git-diff/hunk->signs hunks) '()))
    (git-diff/reconcile-inline! entry pane (if (git-diff/inline-visible? entry) hunks '()))))

;;; Clears each hidden rendering and leaves the visible ones as painted.
(define (git-diff/hide-renderings! pane)
  (let ([entry (git-diff/buffer-entry pane)])
    (unless (git-diff/signs-visible? entry)
      (git-diff/reconcile-signs! entry pane '()))
    (unless (git-diff/inline-visible? entry)
      (git-diff/reconcile-inline! entry pane '()))))

;;; `spawn-async!` callback for `refresh!`'s `git cat-file`; a failure logs at
;;; `failure-severity` — see docs/pipeline.md's "Severity routing".
(define (git-diff/handle-fetch-result! pane failure-severity result)
  (let ([exit-code (hashmap-ref result 'exit)]
        [stdout (hashmap-ref result 'stdout)])
    (if (equal? exit-code 0)
        (let ([hunks (hashmap-ref (diff-buffer-lines pane stdout) 'hunks)])
          (git-diff/entry-set! pane set-git-diff/entry-ref-text! stdout)
          (git-diff/apply-hunks! pane hunks))
        (begin
          (log! (if exit-code failure-severity 'error)
                (string-append "git-diff: `git cat-file` failed: "
                               (string-trim-both (hashmap-ref result 'stderr))))
          (git-diff/entry-set! pane set-git-diff/entry-ref-text! 'unavailable)
          (git-diff/apply-hunks! pane '())))))

;;; Immediate (non-debounced) refresh — `schedule-refresh!` is the debounced entry point.
;;; A buffer without its own ref diffs against `default-ref`.
(define (git-diff/refresh! pane default-ref failure-severity)
  (let* ([entry (git-diff/buffer-entry pane)]
         [path (git-diff/diffable-path pane entry)])
    (when path
      (unless (equal? (git-diff/entry-ref-path entry) path)
        (git-diff/drop-ref-text! pane))
      (let ([ref-text (git-diff/entry-get pane git-diff/entry-ref-text)])
        (cond
          [(string? ref-text)
           (git-diff/apply-hunks! pane (hashmap-ref (diff-buffer-lines pane ref-text) 'hunks))]
          [(and (not ref-text) (not (git-diff/slot-job pane "diff")))
           (git-diff/entry-set! pane set-git-diff/entry-ref-path! path)
           (git-diff/spawn-job! pane "diff" "git"
                                (list "cat-file" "--filters" "--end-of-options"
                                      (string-append (git-diff/buffer-ref pane default-ref)
                                                     ":./" (path-file-name path)))
                                (path-parent path)
                                (lambda (result)
                                  (git-diff/handle-fetch-result! pane failure-severity result)))])))))

;;; Forces a fetch even through a sticky `'unavailable` cache — see docs/pipeline.md.
(define (git-diff/force-refresh! pane default-ref failure-severity)
  (unless (string? (git-diff/entry-get pane git-diff/entry-ref-text))
    (git-diff/entry-set! pane set-git-diff/entry-ref-text! #f))
  (git-diff/refresh! pane default-ref failure-severity))

;;; Drops the cached blob and cancels any fetch in flight without firing its callback.
(define (git-diff/drop-ref-text! pane)
  (git-diff/cancel-job! pane "diff")
  (git-diff/entry-set! pane set-git-diff/entry-ref-text! #f))

;;; Drops the cached blob and any fetch in flight, then schedules a refetch.
(define (git-diff/invalidate-ref! pane default-ref)
  (git-diff/drop-ref-text! pane)
  (git-diff/schedule-refresh! pane default-ref))

;;; `debounce-by`, keyed per buffer, at 150ms — see docs/pipeline.md.
(define git-diff/schedule-refresh!
  (debounce-by 150 (lambda (pane default-ref) (git-diff/refresh! pane default-ref 'trace))
               #:key (lambda (p . _) (buffer-key p))))
