# 최상위 Makefile. 모든 대상을 phase 폴더의 Makefile로 넘긴다.
# phase는 독립된 프로젝트다. 대상 phase는 PHASE로 고른다(기본 phase1).
#   make help            phase1의 대상 목록
#   make api PHASE=phase2  phase2의 예약 API 기동
# phase 폴더 안에서 직접 실행해도 같다: cd phase1 && make api
PHASE ?= phase1

ifeq ($(wildcard $(PHASE)/Makefile),)
$(error '$(PHASE)' 폴더에 Makefile이 없다. PHASE를 확인한다)
endif

.DEFAULT_GOAL := help

%:
	@$(MAKE) --no-print-directory -C $(PHASE) $@
