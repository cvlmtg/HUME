;;; (hume editor) declarations; see libraries/editor.rs.
(import (scheme base) (srfi 1))
(begin
  (define (debounce ms proc)
    (let ((pending #f))
      (lambda args
        (when pending (cancel-timer! pending))
        (letrec ((id (after! ms (lambda ()
                                  (when (equal? pending id) (set! pending #f))
                                  (apply proc args)))))
          (set! pending id)))))

  (define (debounce-by ms proc #:key (key (lambda (first . rest) first)))
    (let ((pending '()))
      (lambda args
        (let* ((k (apply key args))
               (previous (assoc k pending)))
          (when previous (cancel-timer! (cdr previous)))
          (letrec ((id (after! ms (lambda ()
                                    (let ((current (assoc k pending)))
                                      (when (and current (equal? (cdr current) id))
                                        (set! pending (alist-delete k pending equal?))))
                                    (apply proc args)))))
            (set! pending (cons (cons k id) (alist-delete k pending equal?)))))))))
