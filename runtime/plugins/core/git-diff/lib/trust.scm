;;; core:git-diff — trust.scm. See docs/architecture.md's "Folder trust".

(define (git-diff/git-allowed? path)
  (trust-folder? (path-parent path)))

(define (git-diff/git-runs? path)
  (trust-program? (path-parent path)))

;;; Whether `git` may run for `buffer` now, telling the user about its folder when that is why not.
(define (git-diff/ensure-trust! buffer path)
  (unless (git-diff/git-allowed? path)
    (trust-ask! buffer))
  (git-diff/git-runs? path))

;;; Refreshes `buffer`, or clears all git gave it when git may no longer run for it.
(define (git-diff/apply-trust! buffer default-ref)
  (let ([path (buffer-path buffer)])
    (when path
      (if (git-diff/git-allowed? path)
          (git-diff/schedule-refresh! buffer default-ref)
          (begin
            (git-diff/cancel-job! buffer "branch")
            (git-diff/drop-ref-text! buffer)
            (git-diff/apply-hunks! buffer '())
            (set-statusline-text! buffer "git-branch" ""))))))
