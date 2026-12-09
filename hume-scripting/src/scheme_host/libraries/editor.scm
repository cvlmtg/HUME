;;; (hume editor) declarations; see libraries/editor.rs.
(import (scheme base) (scheme eval) (scheme load) (srfi 1) (srfi 128) (srfi 146 hash))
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
            (set! pending (cons (cons k id) (alist-delete k pending equal?))))))))

  (define (%activate-plugin-inline! plugin entry)
    (let ((path (%begin-lazy-activation! plugin entry)))
      (when path
        (guard (e (#t (%finish-lazy-activation! (error-text e))))
          (%load-into-environment path plugin)
          (%finish-lazy-activation! #f)))))

  (define (%load-into-environment path plugin)
    (let* ((made (%plugin-environment plugin))
           (environment (car made)))
      (when (cdr made) (eval (cdr made) environment))
      (load path environment)))

  (define (load-plugin! name #:entry (entry #f)
                            #:config (config (hashmap (make-default-comparator)))
                            #:ref (ref #f))
    (when entry
      (error "load-plugin!: takes no #:entry; a plugin's manifest.scm declares its entries"))
    (let ((next (%load-plugin! name config ref)))
      (cond
        ((string? next)
         (guard (e (#t (%finish-manifest-load! name (error-text e))))
           (%load-into-environment next name)
           (%finish-manifest-load! name #f)))
        (next (%activate-plugin-inline! name #f)))))

  (define (%apply-command! entered name args)
    (let ((depth (%arm-inline-output! name)))
      (dynamic-wind
        (lambda () #t)
        (lambda () (apply (car entered) args))
        (lambda ()
          (dynamic-wind
            (lambda () #t)
            (lambda () (when depth (%restore-inline-output! depth)))
            (lambda () (%leave-command! (cdr entered))))))))

  (define (call! name . args)
    (let ((entered (%enter-command! name)))
      (if entered
          (%apply-command! entered name args)
          (let ((owner (%lazy-command-owner name)))
            (if owner
                (let ((plugin (car owner)) (entry (cadr owner)) (label (caddr owner)))
                  (%activate-plugin-inline! plugin entry)
                  (let ((entered (%enter-command! name)))
                    (cond
                      (entered (%apply-command! entered name args))
                      ((%entry-loaded? plugin entry)
                       (error (string-append "'" name "': plugin '" label
                                             "' loaded but did not define it")))
                      (else
                       (error (string-append "'" name "' unavailable: plugin '" label
                                             "' failed to load"))))))
                (let ((ran (%call-native! name args)))
                  (%finish-paste!)
                  ran))))))

  (define (paste-text! pane text)
    (%paste-text! pane text)
    (%finish-paste!))

  (define (%finish-paste!)
    (when (%start-paste-finish!)
      (for-each (lambda (entry) (%activate-plugin-inline! (car entry) (cadr entry)))
                (%paste-event-plugins))
      (let ((plan (%paste-plan)))
        (%apply-paste! (%paste-answers (car plan) (cadr plan) (caddr plan))))))

  (define (%paste-answers pane requests handlers)
    (map (lambda (request)
           (let loop ((i 0) (text (car request)) (answer #f))
             (if (= i handlers)
                 answer
                 (let ((out (%run-paste-handler i pane text (cadr request))))
                   (if out
                       (loop (+ i 1) out out)
                       (loop (+ i 1) text answer))))))
         requests))

  (define (%run-paste-handler i pane text replaced)
    (let ((entered (%enter-paste-handler! i)))
      (dynamic-wind
        (lambda () #t)
        (lambda ()
          (guard (e (#t (%paste-handler-failed! (error-text e)) #f))
            (%paste-result ((car entered) pane text replaced))))
        (lambda () (%leave-command! (cdr entered)))))))
