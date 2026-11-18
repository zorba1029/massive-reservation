# 최상위 Makefile. 모든 대상을 step 폴더의 Makefile로 넘긴다.
# step은 독립된 프로젝트다. 대상 step은 STEP으로 고른다(기본 step1).
#   make help            step1의 대상 목록
#   make api STEP=step2  step2의 예약 API 기동
# step 폴더 안에서 직접 실행해도 같다: cd step1 && make api
STEP ?= step1

ifeq ($(wildcard $(STEP)/Makefile),)
$(error '$(STEP)' 폴더에 Makefile이 없다. STEP을 확인한다)
endif

.DEFAULT_GOAL := help

%:
	@$(MAKE) --no-print-directory -C $(STEP) $@
